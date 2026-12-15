"""Task spawn: what it costs to start a unit of concurrent work, and to keep a million of them."""

import json
import subprocess
from dataclasses import dataclass
from pathlib import Path

from .host import ROOT
from .measure import Run, run_ok, spread
from .toolchains import Tools

PROGRAMS = ROOT / "programs" / "spawn"
TARGET = ROOT / "target" / "spawn"


@dataclass(frozen=True)
class Size:
    batch: int
    batch_reps: int
    roundtrip: int
    roundtrip_reps: int
    parked: int


TASKS = {False: Size(100_000, 5, 5_000, 5, 1_000_000), True: Size(10_000, 5, 1_000, 5, 100_000)}
THREADS = {False: Size(1_000, 5, 500, 5, 1_000), True: Size(200, 3, 100, 3, 200)}
WORKERS = {False: Size(32, 1, 16, 1, 32), True: Size(8, 2, 4, 2, 8)}
# Fresh processes per row, taken in turns. Many short ones outlast a busy minute; a few long ones do not.
ROUNDS = {False: 11, True: 1}

# (row id, language, label, argument, sizes)
KINDS = (
    ("node-promise", "typescript", "Node promise", "task", TASKS),
    ("tokio-task", "rust", "tokio task", "task", TASKS),
    ("asyncio-task", "python", "asyncio task", "task", TASKS),
    ("rust-thread", "rust", "`std::thread`", "thread", THREADS),
    ("python-thread", "python", "`threading.Thread`", "thread", THREADS),
    ("node-worker", "typescript", "Node worker thread", "thread", WORKERS),
)


def probe_tots(tools: Tools) -> dict[str, object]:
    """Ask tato itself whether it can spawn a tot, so the empty row is evidence and not an opinion."""
    done = subprocess.run([tools.tato, "check", "--json", str(PROGRAMS / "spawn.tato")], capture_output=True, text=True)
    if done.returncode == 0:
        return {"parses": True, "evidence": "`tot` parses, but this suite has no timed tato program yet"}
    first = json.loads(done.stdout.splitlines()[0])
    return {"parses": False, "evidence": f"{first['code']}: {first['message']}"}


def measure(tools: Tools, fast: bool) -> dict[str, object]:
    run_ok([tools.cargo, "build", "--release", "--locked", "--quiet", "--manifest-path", str(PROGRAMS / "rust" / "Cargo.toml"), "--target-dir", str(TARGET)])
    program: dict[str, list[str | Path]] = {
        "rust": [TARGET / "release" / "spawn"],
        "python": [tools.python, PROGRAMS / "spawn.py"],
        "typescript": [tools.node, PROGRAMS / "spawn.ts"],
    }

    def call(lang: str, kind: str, mode: str, n: int, reps: int) -> Run:
        return run_ok([*map(str, program[lang]), kind, mode, str(n), str(reps)])

    samples: dict[tuple[str, str], list[float]] = {}
    for _ in range(ROUNDS[fast]):
        for row, lang, _, kind, sizes in KINDS:
            size = sizes[fast]
            for mode, n, reps in (("batch", size.batch, size.batch_reps), ("roundtrip", size.roundtrip, size.roundtrip_reps)):
                samples.setdefault((row, mode), []).extend(json.loads(call(lang, kind, mode, n, reps).stdout)["ns"])

    rows = []
    for row, lang, label, kind, sizes in KINDS:
        size = sizes[fast]
        empty = call(lang, kind, "parked", 0, 0)
        full = call(lang, kind, "parked", size.parked, 0)
        if json.loads(full.stdout)["live"] != size.parked:
            raise RuntimeError(f"{row}: {full.stdout}")
        batch = spread(samples[row, "batch"])
        rows.append(
            {
                "id": row,
                "lang": lang,
                "label": label,
                "batch_n": size.batch,
                "batch_ns": batch,
                "per_s": 1e9 / batch["median"],
                "roundtrip_ns": spread(samples[row, "roundtrip"]),
                "live": size.parked,
                "live_rss_mb": full.rss_bytes / 1e6 if full.rss_bytes else None,
                "bytes_per_live": (full.rss_bytes - empty.rss_bytes) / size.parked if full.rss_bytes and empty.rss_bytes else None,
            }
        )
    return {"rows": rows, "tato": probe_tots(tools)}
