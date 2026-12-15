"""Startup: how long until the first line of output, from a built artefact and from source."""

from collections.abc import Callable, Sequence
from functools import partial
from pathlib import Path

from .host import ROOT
from .measure import CommandFailed, Run, round_robin, run_ok, summarise
from .toolchains import EXT, TSC_FLAGS, Tools

HELLO = ROOT / "programs" / "hello"

type Row = tuple[str, str | None, str, str, Callable[[], Run]]


def chain(commands: Sequence[Sequence[str]], launched_before: bool = False) -> Run:
    """Run commands one after another, like `a && b`, and charge for all of them.

    macOS scans a binary the first time it runs. `launched_before` gets that over with unpaid.
    """
    runs = [run_ok(argv) for argv in commands[:-1]]
    if launched_before:
        run_ok(commands[-1])
    runs.append(run_ok(commands[-1]))
    return Run(
        sum(r.wall_ns for r in runs),
        sum(r.cpu_ns for r in runs),
        max((r.rss_bytes for r in runs if r.rss_bytes is not None), default=None),
        0,
        runs[-1].stdout,
        "".join(r.stderr for r in runs),
    )


def measure(tools: Tools, out: Path, fast: bool) -> dict[str, object]:
    out.mkdir(parents=True, exist_ok=True)
    src = {lang: HELLO / f"hello.{ext}" for lang, ext in EXT.items()}
    start = {lang: tools.run(lang, src[lang], out) for lang in EXT}
    build = tools.rust_build(src["rust"], out)
    run_ok(build)
    run_ok([tools.tsc, *TSC_FLAGS, "--types", "node", "--outDir", str(out), str(src["typescript"])])
    typecheck = {lang: tools.check(lang, src[lang], out, node_types=True) for lang in ("python", "typescript")}

    # (row id, language, label, what the time buys, how to run it once)
    launch: list[Row] = [
        ("floor", None, "`true`", "an empty process, the floor for every row", partial(chain, [["/usr/bin/true"]])),
        ("rust", "rust", "`./hello`", "a binary compiled earlier", partial(chain, [start["rust"]])),
        ("tato", "tato", "`tato run hello.tato`", "source, type-checked, then interpreted", partial(chain, [start["tato"]])),
        ("python", "python", "`python hello.py`", "source, not type-checked", partial(chain, [start["python"]])),
        ("javascript", "typescript", "`node hello.js`", "JavaScript compiled earlier", partial(chain, [[tools.node, str(out / "hello.js")]])),
        ("typescript", "typescript", "`node hello.ts`", "source, types stripped, not checked", partial(chain, [start["typescript"]])),
    ]
    checked: list[Row] = [
        ("tato", "tato", "`tato run`", "", partial(chain, [start["tato"]])),
        ("rust", "rust", "`rustc && ./hello`", "", partial(chain, [build, start["rust"]], launched_before=True)),
        ("rust-first", "rust", "`rustc && ./hello`, first launch of that binary", "", partial(chain, [build, start["rust"]])),
        ("typescript", "typescript", "`tsc --noEmit --strict && node`", "", partial(chain, [typecheck["typescript"], start["typescript"]])),
        ("python-ty", "python", "`ty check && python`", "", partial(chain, [tools.ty_check(src["python"]), start["python"]])),
        ("python-mypy", "python", "`mypy --strict && python`, cold cache", "", partial(chain, [typecheck["python"], start["python"]])),
    ]
    result: dict[str, object] = {}
    for name, rows, runs in (("launch", launch, 10 if fast else 100), ("checked", checked, 3 if fast else 20)):
        timed = round_robin({row: job for row, _, _, _, job in rows}, runs, warmup=3 if name == "launch" else 1)
        for row, samples in timed.items():
            if row != "floor" and any(r.stdout != "hello\n" for r in samples):
                raise CommandFailed(f"{row} did not print hello: {samples[0].stdout!r}")
        result[name] = {
            "runs": runs,
            "rows": [{"id": row, "lang": lang, "label": label, "note": note, **summarise(timed[row])} for row, lang, label, note, _ in rows],
        }
    return result
