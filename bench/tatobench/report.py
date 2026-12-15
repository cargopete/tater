"""Markdown from a results file. Every figure comes from the JSON, so the two cannot drift apart."""

from collections.abc import Callable, Iterable, Sequence
from typing import Any

from .host import Load
from .toolchains import TITLE

Json = dict[str, Any]

ISSUES = "https://github.com/cargopete/tato/issues"


def sig(x: float, digits: int = 3) -> str:
    """Three significant digits, without scientific notation."""
    if x == 0:
        return "0"
    magnitude = len(str(int(abs(x)))) if abs(x) >= 1 else 0
    return f"{x:,.{max(0, digits - magnitude)}f}" if magnitude < digits else f"{round(x, digits - magnitude):,.0f}"


def big(x: float) -> str:
    return f"{sig(x / 1e6)}M" if x >= 1e6 else f"{sig(x / 1e3)}k" if x >= 1e3 else sig(x)


def size(n: float | None) -> str:
    if n is None:
        return "n/a"
    return f"{sig(n / 1e6)} MB" if n >= 1e6 else f"{sig(n / 1e3)} KB" if n >= 1e3 else f"{sig(n)} bytes"


def span(s: dict[str, float], unit: str, scale: float = 1) -> str:
    """Median, with the quartiles in brackets."""
    return f"{sig(s['median'] / scale)} {unit} ({sig(s['q1'] / scale)}–{sig(s['q3'] / scale)})"


def megabytes(s: dict[str, float] | None) -> str:
    return size(s["median"] * 1e6 if s else None)


def duration(s: dict[str, float]) -> str:
    """Nanoseconds in whatever unit reads best."""
    for unit, scale in (("ms", 1e6), ("µs", 1e3)):
        if s["median"] >= scale:
            return span(s, unit, scale)
    return span(s, "ns")


def table(head: Sequence[str], rows: Iterable[Sequence[str]], left: int = 1) -> str:
    marks = ["---" if i < left else "---:" for i in range(len(head))]
    return "\n".join(f"| {' | '.join(r)} |" for r in (head, marks, *rows))


def who(row: Json) -> str:
    return f"{TITLE[row['lang']]}: {row['label']}" if row.get("lang") else row["label"]


def compile_section(c: Json) -> str:
    large = c["sizes"][-1]
    rows = [
        [
            who(r),
            f"{r['lines']:,}",
            span(r["wall_ms"], "ms"),
            f"{sig(r['cpu_ms']['median'])} ms",
            megabytes(r["rss_mb"]),
            big(r["lines_per_s"]),
            big(r["marginal_lines_per_s"]) if r["marginal_lines_per_s"] else "n/a",
        ]
        for r in sorted(c["rows"], key=lambda r: r["wall_ms"]["median"])
    ]
    return f"""## Compile throughput

One generated program in four languages, {large["lines"]["tato"]:,} non-blank lines of it in tato. All four versions ran and printed
the same answer before anything was timed. Parse and type-check only, {c["runs"]} runs each.

{table(["Checker", "Lines", "Wall", "CPU", "Peak memory", "Lines/s", "Lines/s, startup excluded"], rows)}

These are front ends, not whole compilers: nothing here generates code, which tato gets with [#25]({ISSUES}/25).
Its checker also has less to do than the others: no generics, traits, closures or modules."""


def startup_section(s: Json) -> str:
    launch = [[who(r), r["note"], span(r["wall_ms"], "ms"), megabytes(r["rss_mb"])] for r in sorted(s["launch"]["rows"], key=lambda r: r["wall_ms"]["median"])]
    checked = [
        [who(r), span(r["wall_ms"], "ms"), f"{sig(r['cpu_ms']['median'])} ms"] for r in sorted(s["checked"]["rows"], key=lambda r: r["wall_ms"]["median"])
    ]
    return f"""## Startup

Time to print one line, {s["launch"]["runs"]} runs each.

{table(["Command", "What it starts from", "Wall", "Peak memory"], launch, left=2)}

The same from source to output with the types checked on the way, {s["checked"]["runs"]} runs each.

{table(["Command", "Wall", "CPU"], checked)}

The two Rust rows differ only in who pays for the first launch. macOS scans a binary it has not run before; Linux does not."""


def spawn_section(s: Json) -> str:
    rows = [
        [
            who(r),
            duration(r["batch_ns"]),
            big(r["per_s"]),
            duration(r["roundtrip_ns"]),
            f"{r['live']:,}",
            size(r["bytes_per_live"]),
        ]
        for r in sorted(s["rows"], key=lambda r: r["batch_ns"]["median"])
    ]
    rows.append(["**tato: tot**", "not implemented", "n/a", "n/a", "n/a", "n/a"])
    return f"""## Task spawn

Batch: spawn many, then await them all, per task. Round trip: spawn one and await it before the next. Memory: peak
resident memory with that many tasks alive at once, per task. Node promises and asyncio tasks share one thread; tokio
spreads its tasks over every core.

{table(["Unit of work", "Batch", "Tasks/s", "Round trip", "Alive at once", "Memory each"], rows)}

tato cannot spawn a tot yet, so there is no number for it. Asked to check a program that spawns one, it answers
`{s["tato"]["evidence"].replace("`", "")}`. The row fills in when the tots runtime lands ([#10]({ISSUES}/10), [#27]({ISSUES}/27))."""


def share(r: Json) -> str:
    return f"{r['k']}/{r['n']} ({r['rate'] * 100:.0f}%)"


def interval(r: Json) -> str:
    return f"{r['low'] * 100:.0f}–{r['high'] * 100:.0f}%"


def count(x: float | None) -> str:
    return "n/a" if x is None else f"{x:,.0f}"


def authoring_section(a: Json) -> str:
    parts = [
        f"""## Programs a model wrote, first try

{a["tasks"]["core"]} core tasks and {a["tasks"]["hard"]} hard ones, {a["cases"]} hidden test cases. One attempt per task and language: no tools, no
compiler output, no retries. The replies are recorded in `authoring/samples/`; these tables re-compile and re-test them."""
    ]
    if a["pooled"]:
        rows = [[TITLE[r["lang"]], share(r["compiled"]), interval(r["compiled"]), share(r["passed"])] for r in a["pooled"]]
        parts.append(table(["All models and tiers", "Compiles", "95% interval", "Passes hidden tests"], rows))
    for m in a["models"]:
        rows = [
            [
                r["tier"],
                TITLE[r["lang"]],
                share(r["compiled"]),
                interval(r["compiled"]),
                share(r["passed"]),
                count(r["output_tokens"]),
                count(r["thinking_tokens"]),
                count(r["input_tokens"]),
            ]
            for r in m["rows"]
        ]
        parts.append(f"### `{m['model']}`, recorded {m['recorded'][0][:10]}")
        head = ["Tier", "Language", "Compiles", "95% interval", "Passes hidden tests", "Output tokens, median", "Of which reasoning", "Input tokens, median"]
        parts.append(table(head, rows, left=2))
        if m["stale_prompts"]:
            parts.append(f"{m['stale_prompts']} of these were recorded with an older version of their prompt.")
        failures = [
            [p["task"], TITLE[p["lang"]], "does not compile" if not p["compiled"] else "fails a test", p["error"].replace("|", "\\|")]
            for p in m["programs"]
            if not p["passed"]
        ]
        parts.append(table(["Task", "Language", "Result", "First error"], failures, left=4) if failures else "Every program passed.")
    if not a["models"]:
        parts.append("No recorded samples.")
    parts.append(
        "tato prompts carry a one-page language guide (`authoring/tato-primer.md`), because no model has seen tato in training. The other "
        "three get none. The tasks stay inside what tato can express today: integers, text, lists, records and sum types."
    )
    return "\n\n".join(parts)


SECTIONS: dict[str, Callable[[Json], str]] = {"compile": compile_section, "startup": startup_section, "spawn": spawn_section, "authoring": authoring_section}


def render(result: Json) -> str:
    h = result["hardware"]
    gpu = result.get("other_gpu_busy", {})
    others = ", ".join(f"{Load(cores, gpu.get(name))} during {name}" for name, cores in result["other_cores_busy"].items() if name != "authoring")
    clusters = f" ({' + '.join(h['core_clusters'])})" if h["core_clusters"] else ""
    head = [
        f"# tato-bench results{' (fast subset)' if result['fast'] else ''}",
        f"{h['chip']}{f' ({h["model"]})' if h['model'] else ''}, {h['cores']} cores{clusters}, {h['memory_gb']} GB, {h['os']}, {h['arch']}. "
        f"Measured {result['measured_at'][:10]} on tato `{result['tato_commit']}`. Times are medians with the quartiles "
        f"in brackets. Kept busy by everything else on the machine, on average: {others or 'not measured'}.",
        ", ".join(v if k != "tokio" else f"tokio {v}" for k, v in versions(result["tools"]).items()) + ".",
    ]
    if result["fast"]:
        head.append("The fast subset checks that the harness works. Its runs are too few and too small to quote.")
    return "\n\n".join([*head, *(SECTIONS[name](result[name]) for name in SECTIONS if name in result)]) + "\n"


def versions(tools: dict[str, str | None]) -> dict[str, str]:
    """`rustc 1.98.1 (48a229cea 2026-09-01) (Homebrew)` is more than a reader needs."""
    short = {}
    for name, text in tools.items():
        number = next((w.lstrip("v") for w in (text or "unknown").split() if w.lstrip("v")[:1].isdigit()), "unknown")
        short[name] = f"{name} {number}" if name != "tokio" else number
    return short
