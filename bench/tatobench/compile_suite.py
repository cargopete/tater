"""Compile throughput: how fast each language's checker gets through the same program."""

from functools import partial
from pathlib import Path
from typing import Any

from . import corpus
from .measure import CommandFailed, round_robin, run_ok, summarise
from .toolchains import EXT, LANGS, Tools

# ~10k and ~100k lines of tato. The gap between the two sizes is what "startup excluded" is made of.
FULL_UNITS = (304, 3008)
FAST_UNITS = (32, 128)

# (row id, language, label shown in the table)
CHECKERS = (
    ("tato", "tato", "`tato check`"),
    ("rustc", "rust", "`rustc --emit=metadata`"),
    ("tsc", "typescript", "`tsc --noEmit --strict`"),
    ("ty", "python", "`ty check`"),
    ("mypy", "python", "`mypy --strict`, cold cache"),
)


def prove_equivalent(tools: Tools, sources: dict[str, Path], out: Path) -> str:
    """Run all four programs. If they disagree they are not the same program and nothing gets timed."""
    run_ok(tools.rust_build(sources["rust"], out))
    answers = {lang: run_ok(tools.run(lang, sources[lang], out)).stdout.strip() for lang in LANGS}
    if len(set(answers.values())) != 1 or not answers["tato"]:
        raise CommandFailed(f"the corpus programs disagree: {answers}")
    return answers["tato"]


def measure(tools: Tools, out: Path, fast: bool) -> dict[str, object]:
    runs = 3 if fast else 10
    out.mkdir(parents=True, exist_ok=True)
    sizes: list[dict[str, Any]] = []
    for units in FAST_UNITS if fast else FULL_UNITS:
        sources, lines = {}, {}
        for lang in LANGS:
            text = corpus.generate(lang, units)
            sources[lang] = out / f"corpus_{units}.{EXT[lang]}"
            sources[lang].write_text(text)
            lines[lang] = corpus.count_lines(text)
        answer = prove_equivalent(tools, sources, out)

        argv = {row: tools.ty_check(sources[lang]) if row == "ty" else tools.check(lang, sources[lang], out) for row, lang, _ in CHECKERS}
        timed = round_robin({row: partial(run_ok, argv[row]) for row in argv}, runs)
        sizes.append(
            {
                "units": units,
                "lines": lines,
                "answer": answer,
                "checkers": {row: summarise(timed[row]) for row, _, _ in CHECKERS},
            }
        )
    small, large = sizes
    rows = []
    for row, lang, label in CHECKERS:
        a, b = small["checkers"][row], large["checkers"][row]
        line_gap = large["lines"][lang] - small["lines"][lang]
        wall_gap = b["wall_ms"]["median"] - a["wall_ms"]["median"]
        rows.append(
            {
                "id": row,
                "lang": lang,
                "label": label,
                "lines": large["lines"][lang],
                **b,
                "lines_per_s": large["lines"][lang] / b["wall_ms"]["median"] * 1000,
                # Meaningless if the larger corpus was not measurably slower, so say nothing then.
                "marginal_lines_per_s": line_gap / wall_gap * 1000 if wall_gap > 0 else None,
            }
        )
    return {"runs": runs, "sizes": sizes, "rows": rows}
