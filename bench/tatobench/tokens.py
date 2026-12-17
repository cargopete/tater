"""Tokens per equivalent program: the reference solution of every task, in each language.

Real tokenizers belong to the model providers, and none of them ships with this repo. So there are two kinds of
counter, and the report says which one made each number:

- `pieces`: a stand-in that needs nothing installed. It splits text the way the pre-tokenizer of GPT-style BPE
  vocabularies does (words, numbers, runs of punctuation, runs of whitespace), so it is a lower bound on what such
  a tokenizer produces. Whitespace runs count as one piece, which is how indentation gets cheap there.
- `o200k_base` and `cl100k_base`: the real OpenAI vocabularies, when `tiktoken` is importable. Anthropic's
  tokenizer is not public, so no Claude count is made here.

Only what a model reads and writes is counted: the solution file as it stands in `authoring/tasks/<task>/`.
"""

import importlib
import re
from collections import Counter as Tally
from collections.abc import Callable, Iterable
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .authoring import TASKS
from .toolchains import EXT, LANGS

type Counter = Callable[[str], int]

# The shape of the GPT-4 pre-tokenizer pattern, without the contractions: a word with its leading space, a number,
# a run of punctuation, a newline run, other whitespace.
PIECE = re.compile(r" ?[^\W\d_]+| ?\d{1,3}| ?[^\s\w]+\n*|\s*\n+|\s+", re.UNICODE)


def pieces(text: str) -> int:
    return len(PIECE.findall(text))


def encoder(enc: Any) -> Counter:
    return lambda text: len(enc.encode(text, disallowed_special=()))


def counters() -> dict[str, Counter]:
    """The counters that work on this machine. `pieces` always does; tiktoken's need its package and its cached files."""
    found: dict[str, Counter] = {"pieces": pieces}
    try:
        tiktoken = importlib.import_module("tiktoken")
    except ImportError:
        return found
    for name in ("o200k_base", "cl100k_base"):
        try:
            enc = tiktoken.get_encoding(name)
        except Exception:  # no network for the vocabulary file, or no cache
            continue
        found[name] = encoder(enc)
    return found


@dataclass(frozen=True)
class Row:
    task: str
    counts: dict[str, dict[str, int]]  # language -> counter -> tokens


def solution(task: str, lang: str, root: Path = TASKS) -> str:
    return (root / task / f"solution.{EXT[lang]}").read_text()


def measure(root: Path = TASKS, use: dict[str, Counter] | None = None) -> list[Row]:
    use = use or counters()
    names = sorted(p.name for p in root.iterdir() if (p / "task.toml").exists())
    return [Row(n, {lang: {c: f(solution(n, lang, root)) for c, f in use.items()} for lang in LANGS}) for n in names]


def totals(rows: Iterable[Row], counter: str) -> dict[str, int]:
    rows = list(rows)
    return {lang: sum(r.counts[lang][counter] for r in rows) for lang in LANGS}


def cheaper_tasks(rows: Iterable[Row], counter: str) -> dict[str, int]:
    """For each other language, on how many tasks tato needs strictly fewer tokens."""
    rows = list(rows)
    return {lang: sum(r.counts["tato"][counter] < r.counts[lang][counter] for r in rows) for lang in LANGS if lang != "tato"}


def costliest(task_names: Iterable[str], lang: str, root: Path = TASKS, top: int = 15) -> list[tuple[str, int]]:
    """The pieces that make up most of a language's text, with how often each occurs. Whitespace is shown as its own kind."""
    tally: Tally[str] = Tally()
    for n in task_names:
        for p in PIECE.findall(solution(n, lang, root)):
            tally["<newline+indent>" if p.isspace() and "\n" in p else "<spaces>" if p.isspace() else p.strip() or p] += 1
    return tally.most_common(top)


def render(rows: list[Row]) -> str:
    from .report import table
    from .toolchains import TITLE

    names = list(rows[0].counts["tato"]) if rows else []
    parts = ["# Tokens per equivalent program", f"{len(rows)} tasks, the reference solution of each. Counters: {', '.join(names)}."]
    for c in names:
        tot = totals(rows, c)
        wins = cheaper_tasks(rows, c)
        body = [[TITLE[lang], f"{tot[lang]:,}", f"{tot[lang] / tot['tato']:.2f}x", "" if lang == "tato" else f"{wins[lang]} of {len(rows)}"] for lang in LANGS]
        parts.append(f"## {c}")
        parts.append(table(["Language", "Total tokens", "Relative to tato", "Tasks where tato is cheaper"], body, left=1))
        per = [[r.task, *(f"{r.counts[lang][c]:,}" for lang in LANGS)] for r in rows]
        parts.append(table(["Task", *(TITLE[lang] for lang in LANGS)], per, left=1))
    top = costliest([r.task for r in rows], "tato")
    parts.append("## What tato spends its pieces on")
    parts.append(table(["Piece", "Occurrences in tato"], [[f"`{p}`", f"{n:,}"] for p, n in top], left=1))
    return "\n\n".join(parts) + "\n"
