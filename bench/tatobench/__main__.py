"""tato-bench: tato against Python, TypeScript and Rust on the numbers that can be measured today."""

import argparse
import json
import shutil
import sys
from pathlib import Path

from . import authoring, compile_suite, host, report, spawn, startup
from .toolchains import LANGS, MissingTool, Tools

SUITES = ("compile", "startup", "spawn", "authoring")


# The mock model's recordings: scratch output, never part of the committed results.
MOCK_HOME = host.ROOT / "out" / "mock-samples"


def say(text: str) -> None:
    print(text, file=sys.stderr, flush=True)


def run(args: argparse.Namespace) -> None:
    tools = Tools.find(args.tato)
    scratch = host.ROOT / "out" / "work"
    shutil.rmtree(scratch, ignore_errors=True)
    result: dict[str, object] = {
        "schema": 1,
        "fast": args.fast,
        "measured_at": host.now(),
        "hardware": host.hardware(),
        "tato_commit": host.tato_commit(),
        "tools": tools.versions(),
    }
    others: dict[str, host.Load] = {}
    suites = {
        "compile": lambda: compile_suite.measure(tools, scratch / "compile", args.fast),
        "startup": lambda: startup.measure(tools, scratch / "startup", args.fast),
        "spawn": lambda: spawn.measure(tools, args.fast),
        "authoring": lambda: authoring.measure(tools, scratch / "authoring", args.fast, MOCK_HOME if args.mock else None),
    }
    for name in SUITES:
        if name in args.only:
            say(f"{name} ...")
            # Scoring recorded programs is not timed, so nothing can disturb it.
            limit = None if name == "authoring" else args.quiet
            result[name], others[name] = host.undisturbed(suites[name], limit, say)
    result["other_cores_busy"] = {name: round(load.cores, 2) for name, load in others.items()}
    result["other_gpu_busy"] = {name: load.gpu and round(load.gpu, 3) for name, load in others.items()}
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / f"{args.name}.json").write_text(json.dumps(result, indent=1, ensure_ascii=False) + "\n")
    text = report.render(result)
    (args.out / f"{args.name}.md").write_text(text)
    print(text)


def record(args: argparse.Namespace) -> None:
    tasks = [t for t in authoring.load_tasks() if not args.task or t.name in args.task]
    if args.mock:
        path = authoring.record("mock", None, tasks, args.lang or LANGS, args.jobs, say, MOCK_HOME)
    elif args.model and args.command:
        path = authoring.record(args.model, args.command, tasks, args.lang or LANGS, args.jobs, say)
    else:
        raise SystemExit("record needs --mock, or --model ID -- COMMAND")
    say(f"recorded in {path.relative_to(host.ROOT)}")


def main() -> int:
    parser = argparse.ArgumentParser(prog="tato-bench", description=__doc__)
    commands = parser.add_subparsers(required=True)

    p = commands.add_parser("run", help="measure, then write a JSON file and a markdown table")
    p.add_argument("--fast", action="store_true", help="a small subset for CI; not for quoting")
    p.add_argument("--only", nargs="+", choices=SUITES, default=SUITES)
    p.add_argument(
        "--quiet", type=float, metavar="CORES", help="repeat a timed suite until everything else used fewer cores than this meanwhile, and hardly any GPU"
    )
    p.add_argument("--mock", action="store_true", help="score the `mock` model's recordings (out/mock-samples/) instead of authoring/samples/")
    p.add_argument("--tato", help="tato binary to measure (default: target/release/tato)")
    p.add_argument("--out", type=Path, default=host.ROOT / "out")
    p.add_argument("--name", default="latest", help="file name for the results, without extension")
    p.set_defaults(do=run)

    p = commands.add_parser("record", help="ask a model for the programs that have no recording yet")
    p.add_argument("--model", help="model id, stored with every sample")
    p.add_argument("--mock", action="store_true", help="the `mock` model: reference solutions, no key, written to out/mock-samples/")
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--task", nargs="+")
    p.add_argument("--lang", nargs="+", choices=LANGS)
    p.add_argument("command", nargs="*", help="after `--`: a command that reads a prompt on stdin and prints the reply")
    p.set_defaults(do=record)

    p = commands.add_parser("report", help="render a results file as markdown again")
    p.add_argument("file", type=Path)
    p.set_defaults(do=lambda a: print(report.render(json.loads(a.file.read_text())), end=""))

    args = parser.parse_args()
    try:
        args.do(args)
    except (MissingTool, RuntimeError) as e:
        say(f"tato-bench: {e}")
        return 1
    return 0


sys.exit(main())
