"""Authoring eval: a model writes a program once, and the compiler and hidden tests mark it.

Replies are recorded under `authoring/samples/`, so scoring needs no model, no key and no network.
"""

import hashlib
import itertools
import json
import math
import os
import re
import subprocess
import tempfile
import tomllib
from collections.abc import Callable, Iterable, Sequence
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

from .host import ROOT, now
from .measure import spread
from .neutral import CallExpr, Interface, NotationError, camel, driver_text, fn_text, parse_decl, parse_fn, parse_value, types_text
from .toolchains import EXT, LANGS, TITLE, TSC_FLAGS, Tools

HOME = ROOT / "authoring"
TASKS = HOME / "tasks"
SAMPLES = HOME / "samples"
PRIMER = HOME / "tato-primer.md"
TIMEOUT_S = 20
TIERS = ("core", "hard")

type Usage = dict[str, int | None]

GATE = {
    "tato": "`tato check`",
    "python": "`mypy --strict` on Python 3.14",
    "typescript": "`tsc --strict` from TypeScript 7",
    "rust": "`rustc` with edition 2024",
}


@dataclass(frozen=True)
class Task:
    name: str
    tier: str
    title: str
    prompt: str
    api: Interface
    cases: list[tuple[CallExpr, object]]


def load_task(path: Path) -> Task:
    raw = tomllib.loads((path / "task.toml").read_text())
    api = Interface([parse_decl(t) for t in raw["types"]], [parse_fn(f) for f in raw["fns"]])
    cases = []
    for text, want in raw["cases"]:
        call = parse_value(text)
        if not isinstance(call, CallExpr):
            raise NotationError(f"{path.name}: a case has to call a function, not {text!r}")
        cases.append((call, parse_value(want)))
    tier = raw.get("tier", "core")
    if tier not in TIERS:
        raise NotationError(f"{path.name}: no such tier: {tier!r}")
    return Task(path.name, tier, raw["title"], raw["prompt"], api, cases)


def load_tasks() -> list[Task]:
    return [load_task(p) for p in sorted(TASKS.iterdir()) if (p / "task.toml").exists()]


def spelled(task: Task, lang: str) -> str:
    """The task text with names the way the language's own signatures spell them."""
    if lang != "typescript":
        return task.prompt
    names = {f.name for f in task.api.fns} | {n for f in task.api.fns for n, _ in f.params}
    names |= {n for d in task.api.decls for n, _ in (*d.fields, *(p for _, payload in d.variants for p in payload))}
    return re.sub(r"\b[a-z]+(?:_[a-z]+)+\b", lambda m: camel(m[0]) if m[0] in names else m[0], task.prompt)


def prompt_for(task: Task, lang: str) -> str:
    """Same words for every language. Only tato gets a language guide: no model has seen tato before."""
    types = types_text(lang, task.api)
    parts = [PRIMER.read_text().strip()] if lang == "tato" else []
    parts.append(f"Write a {TITLE[lang]} module: {task.title}.\n\n{spelled(task, lang)}")
    if types:
        parts.append(f"The file must contain these type declarations unchanged:\n\n```{lang}\n{types}\n```")
    signatures = "\n".join(fn_text(lang, f) for f in task.api.fns)
    parts.append(f"It must define these functions with exactly these signatures:\n\n```{lang}\n{signatures}\n```")
    parts.append(
        f"The file has to pass {GATE[lang]}, then hidden tests that call those functions. Add helper functions if you need them, "
        "but no main function, no tests and no input or output. Use only the standard library. "
        "Reply with the complete file in one fenced code block and nothing else."
    )
    return "\n\n".join(parts) + "\n"


def digest(prompt: str) -> str:
    return hashlib.sha256(prompt.encode()).hexdigest()[:16]


def code_from(reply: str) -> str:
    """The longest fenced block, or the whole reply if the model skipped the fence."""
    blocks = re.findall(r"^```[^\n]*\n(.*?)^```", reply, flags=re.S | re.M)
    return max(blocks, key=len) if blocks else reply


@dataclass(frozen=True)
class Verdict:
    compiled: bool
    passed: bool
    cases: int
    cases_passed: int
    # The first complaint, with paths and line numbers of this machine removed.
    error: str | None
    lines: int


def call(argv: Sequence[str | Path]) -> tuple[int, str]:
    try:
        done = subprocess.run([str(a) for a in argv], capture_output=True, text=True, timeout=TIMEOUT_S, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return 124, f"timed out after {TIMEOUT_S} s"
    return done.returncode, done.stdout + done.stderr


def first_error(lang: str, output: str) -> str:
    """One line that names the mistake, for the table of what went wrong."""
    if lang == "tato":
        for line in output.splitlines():
            if line.startswith("{"):
                d = json.loads(line)
                if "code" in d:
                    return f"{d['code']} {d['slug']}: {d['message']}"
    patterns = {
        "python": r"error: (.+)",
        "typescript": r"error (TS\d+: .+)",
        "rust": r"^error(\[E\d+\]: .+|: .+)",
    }
    if lang in patterns and (m := re.search(patterns[lang], output, flags=re.M)):
        return m.group(1).removeprefix(": ")
    tail = [line for line in output.strip().splitlines() if line.strip()]
    return re.sub(r"/\S*/", "", tail[-1])[:200] if tail else "no output"


def gate(tools: Tools, lang: str, src: Path, out: Path) -> tuple[int, str]:
    """Does the submission, on its own, compile?"""
    match lang:
        case "tato":
            return call([tools.tato, "check", "--json", src])
        case "python":
            return call([tools.mypy, "--strict", "--cache-dir", out / ".mypy", src])
        case "typescript":
            return call([tools.tsc, "--noEmit", *TSC_FLAGS, "--moduleDetection", "force", "--types", "node", src])
        case "rust":
            # A library, because a submission has no main. Warnings are allowed, as they are in every gate.
            return call([tools.rustc, "--edition", "2024", "--crate-type", "lib", "--emit=metadata", "-o", out / "lib.rmeta", src])
    raise ValueError(lang)


def execute(tools: Tools, lang: str, src: Path, out: Path) -> tuple[int, str]:
    match lang:
        case "tato":
            return call([tools.tato, "run", src])
        case "python":
            return call([tools.python, src])
        case "typescript":
            return call([tools.node, src])
        case "rust":
            code, text = call([tools.rustc, "--edition", "2024", "-o", out / "main", src])
            return (code, text) if code else call([out / "main"])
    raise ValueError(lang)


def judge(tools: Tools, task: Task, lang: str, code: str, out: Path) -> Verdict:
    """Compile the program as written, then again with the hidden tests appended, and run it."""
    out.mkdir(parents=True, exist_ok=True)
    total, lines = len(task.cases), sum(1 for line in code.splitlines() if line.strip())
    alone = out / f"solution.{EXT[lang]}"
    alone.write_text(code)
    status, text = gate(tools, lang, alone, out)
    if status != 0:
        return Verdict(False, False, total, 0, first_error(lang, text), lines)
    tested = out / f"tested.{EXT[lang]}"
    tested.write_text(code.rstrip("\n") + "\n\n" + driver_text(lang, task.api, task.cases))
    status, text = execute(tools, lang, tested, out)
    printed = [line for line in text.splitlines() if line in ("true", "false", "end")]
    good = printed.count("true")
    if status == 0 and good == total and printed[-1:] == ["end"]:
        return Verdict(True, True, total, total, None, lines)
    error = f"{good} of {total} cases passed" if printed[-1:] == ["end"] else f"stopped after {len(printed)} of {total} cases: {first_error('', text)}"
    return Verdict(True, False, total, good, error, lines)


def judge_all(tools: Tools, jobs: Iterable[tuple[Task, str, str, str]], out: Path) -> list[Verdict]:
    """Jobs are (task, lang, code, unique id). Scoring is not timed, so it can use every core."""

    def one(job: tuple[Task, str, str, str]) -> Verdict:
        task, lang, code, key = job
        return judge(tools, task, lang, code, out / key)

    with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        return list(pool.map(one, jobs))


def reference(task: Task, lang: str) -> str:
    """A known-good answer: the generated declarations, then the functions in `solution.*`."""
    types = types_text(lang, task.api)
    body = (TASKS / task.name / f"solution.{EXT[lang]}").read_text()
    return f"{types}\n\n\n{body}" if types else body


def check_references(tools: Tools, tasks: list[Task], langs: Sequence[str], out: Path) -> list[str]:
    """Every task must be solvable in every language under the same gate, or its scores mean nothing."""
    jobs = [(t, lang, reference(t, lang), f"reference/{t.name}/{lang}") for t in tasks for lang in langs]
    return [f"{t.name} in {lang}: {v.error}" for (t, lang, _, _), v in zip(jobs, judge_all(tools, jobs, out), strict=True) if not v.passed]


@dataclass(frozen=True)
class Sample:
    task: str
    lang: str
    model: str
    recorded_at: str
    prompt: str
    reply: str
    # Token counts as the model's provider reported them, or None.
    input_tokens: int | None
    output_tokens: int | None
    thinking_tokens: int | None


def parse_output(text: str) -> tuple[str, Usage]:
    """A model command prints its reply as plain text, or as a JSON object with `result` and `usage`."""
    nothing: Usage = {"input_tokens": None, "output_tokens": None, "thinking_tokens": None}
    try:
        obj = json.loads(text)
    except ValueError:
        return text, nothing
    if not isinstance(obj, dict) or not isinstance(obj.get("result"), str):
        return text, nothing
    if obj.get("is_error"):
        raise RuntimeError(f"the model command reported an error: {obj['result'][:300]}")
    usage = obj.get("usage") or {}
    cached = usage.get("cache_creation_input_tokens", 0) + usage.get("cache_read_input_tokens", 0)
    return obj["result"], {
        "input_tokens": usage["input_tokens"] + cached if "input_tokens" in usage else None,
        "output_tokens": usage.get("output_tokens"),
        "thinking_tokens": (usage.get("output_tokens_details") or {}).get("thinking_tokens"),
    }


def ask(command: Sequence[str], prompt: str) -> tuple[str, Usage]:
    """One shot, from an empty directory, so the model cannot look at the tasks or at this repository."""
    with tempfile.TemporaryDirectory() as empty:
        done = subprocess.run(list(command), input=prompt, capture_output=True, text=True, timeout=600, cwd=empty)
    if done.returncode != 0 or not done.stdout.strip():
        raise RuntimeError(f"the model command failed with exit {done.returncode}: {(done.stderr or done.stdout)[-300:]}")
    return parse_output(done.stdout)


def load_samples(path: Path) -> list[Sample]:
    return [Sample(**json.loads(line)) for line in path.read_text().splitlines() if line.strip()]


def save_samples(path: Path, samples: Iterable[Sample]) -> None:
    ordered = sorted(samples, key=lambda s: (s.task, LANGS.index(s.lang)))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(asdict(s), ensure_ascii=False) + "\n" for s in ordered))


def mock_reply(task: Task, lang: str) -> tuple[str, Usage]:
    """The `mock` model: answers every prompt with the reference solution, so CI can run the whole harness with no key."""
    return f"```\n{reference(task, lang)}\n```", {"input_tokens": None, "output_tokens": None, "thinking_tokens": None}


def record(
    model: str,
    command: Sequence[str] | None,
    tasks: list[Task],
    langs: Sequence[str],
    workers: int,
    say: Callable[[str], None],
    home: Path | None = None,
) -> Path:
    """Ask for every program that has no recording for its current prompt. One attempt each, kept whatever it is.

    With no command the `mock` model answers, from the reference solutions. Its recordings belong in `home`, outside `samples/`.
    """
    path = (home or SAMPLES) / f"{model}.jsonl"
    samples = {(s.task, s.lang): s for s in (load_samples(path) if path.exists() else [])}
    wanted = []
    for task in tasks:
        for lang in langs:
            prompt = prompt_for(task, lang)
            old = samples.get((task.name, lang))
            if old is None or old.prompt != digest(prompt):
                wanted.append((task, lang, prompt))
    say(f"{len(wanted)} to record")
    failed = 0
    with ThreadPoolExecutor(workers) as pool:
        waiting = {
            (pool.submit(ask, command, prompt) if command else pool.submit(mock_reply, task, lang)): (task, lang, prompt) for task, lang, prompt in wanted
        }
        for i, done in enumerate(as_completed(waiting), 1):
            task, lang, prompt = waiting[done]
            try:
                reply, usage = done.result()
            except (RuntimeError, subprocess.TimeoutExpired) as e:
                # A failed call is not a failed program: leave a gap that the next run fills.
                failed += 1
                say(f"[{i}/{len(wanted)}] {task.name} {lang}: {e}")
                continue
            samples[task.name, lang] = Sample(task.name, lang, model, now(), digest(prompt), reply, **usage)
            save_samples(path, samples.values())
            say(f"[{i}/{len(wanted)}] {task.name} {lang}: {usage['output_tokens']} tokens")
    if failed:
        raise RuntimeError(f"{failed} calls failed; run the same command again to fill the gaps")
    return path


def wilson(k: int, n: int) -> tuple[float, float]:
    """95% interval for a proportion. With 30 programs it is wide, and the report should show that."""
    z = 1.959964
    p, d = k / n, 1 + z * z / n
    mid, half = p + z * z / (2 * n), z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n))
    return (mid - half) / d, (mid + half) / d


def rate(k: int, n: int) -> dict[str, float | int]:
    low, high = wilson(k, n)
    return {"k": k, "n": n, "rate": k / n, "low": low, "high": high}


def median_of(values: Iterable[int | None]) -> float | None:
    known = [v for v in values if v is not None]
    return spread(known)["median"] if known else None


def score(tools: Tools, tasks: list[Task], samples: list[Sample], out: Path) -> dict[str, Any]:
    by_name = {t.name: t for t in tasks}
    samples = [s for s in samples if s.task in by_name]
    verdicts = judge_all(tools, [(by_name[s.task], s.lang, code_from(s.reply), f"{s.model}/{s.task}/{s.lang}") for s in samples], out)
    stale = sum(1 for s in samples if s.prompt != digest(prompt_for(by_name[s.task], s.lang)))
    rows = []
    for tier, lang in itertools.product(TIERS, LANGS):
        mine = [(s, v) for s, v in zip(samples, verdicts, strict=True) if s.lang == lang and by_name[s.task].tier == tier]
        if not mine:
            continue
        rows.append(
            {
                "tier": tier,
                "lang": lang,
                "compiled": rate(sum(v.compiled for _, v in mine), len(mine)),
                "passed": rate(sum(v.passed for _, v in mine), len(mine)),
                "output_tokens": median_of(s.output_tokens for s, _ in mine),
                "thinking_tokens": median_of(s.thinking_tokens for s, _ in mine),
                "input_tokens": median_of(s.input_tokens for s, _ in mine),
                "lines": median_of(v.lines for _, v in mine),
            }
        )
    return {
        "model": samples[0].model,
        "recorded": [min(s.recorded_at for s in samples), max(s.recorded_at for s in samples)],
        "stale_prompts": stale,
        "rows": rows,
        "programs": [{"task": s.task, "lang": s.lang, **asdict(v), "output_tokens": s.output_tokens} for s, v in zip(samples, verdicts, strict=True)],
    }


def pooled(models: Sequence[dict[str, Any]]) -> list[dict[str, Any]]:
    """The headline: every recorded program of a language, whichever model wrote it."""
    rows: list[dict[str, Any]] = []
    for lang in LANGS:
        mine = [p for m in models for p in m["programs"] if p["lang"] == lang]
        if mine:
            rows.append({"lang": lang} | {what: rate(sum(p[what] for p in mine), len(mine)) for what in ("compiled", "passed")})
    return rows


def measure(tools: Tools, out: Path, fast: bool, samples: Path | None = None) -> dict[str, object]:
    """Score every recording. Fast mode takes every third task, which keeps both tiers in."""
    tasks = load_tasks()[:: 3 if fast else 1]
    broken = check_references(tools, tasks, LANGS, out)
    if broken:
        raise RuntimeError("a reference solution no longer passes, so the scores cannot be trusted:\n" + "\n".join(broken))
    recorded = sorted((samples or SAMPLES).glob("*.jsonl"))
    models = [score(tools, tasks, load_samples(path), out) for path in recorded]
    return {
        "tasks": {tier: sum(t.tier == tier for t in tasks) for tier in TIERS},
        "cases": sum(len(t.cases) for t in tasks),
        "pooled": pooled(models),
        "models": models,
    }
