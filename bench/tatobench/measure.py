"""Run a command once and say exactly what it cost: wall time, CPU time and peak memory.

`wait4` gives the child's own rusage, so a compiler that uses ten cores shows ten cores of CPU
instead of looking like a fast single-threaded one.
"""

import os
import resource
import statistics
import sys
import tempfile
import time
from collections.abc import Callable, Sequence
from dataclasses import dataclass

MACOS = sys.platform == "darwin"
# ru_maxrss is bytes on macOS and kilobytes everywhere else.
RSS_UNIT = 1 if MACOS else 1024


class CommandFailed(Exception):
    pass


@dataclass(frozen=True)
class Run:
    wall_ns: int
    cpu_ns: int
    # None if it could not be seen, see `peak_memory`.
    rss_bytes: int | None
    code: int
    stdout: str
    stderr: str


def peak_memory(usage: resource.struct_rusage) -> int | None:
    """Linux starts a child's peak at that of the process that spawned it, which hides everything smaller."""
    floor = 0 if MACOS else resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    return usage.ru_maxrss * RSS_UNIT if usage.ru_maxrss > floor else None


def run(argv: Sequence[str], cwd: str | None = None) -> Run:
    argv = [str(a) for a in argv]
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        actions = [
            (os.POSIX_SPAWN_OPEN, 0, os.devnull, os.O_RDONLY, 0),
            (os.POSIX_SPAWN_DUP2, out.fileno(), 1),
            (os.POSIX_SPAWN_DUP2, err.fileno(), 2),
        ]
        here = os.getcwd()
        if cwd:
            os.chdir(cwd)
        try:
            start = time.perf_counter_ns()
            pid = os.posix_spawnp(argv[0], argv, os.environ, file_actions=actions)
            _, status, usage = os.wait4(pid, 0)
            wall = time.perf_counter_ns() - start
        finally:
            os.chdir(here)
        texts = []
        for f in (out, err):
            f.seek(0)
            texts.append(f.read().decode("utf-8", "replace"))
    cpu = int((usage.ru_utime + usage.ru_stime) * 1e9)
    return Run(wall, cpu, peak_memory(usage), os.waitstatus_to_exitcode(status), *texts)


def run_ok(argv: Sequence[str], cwd: str | None = None) -> Run:
    """A benchmark of a command that failed is not a benchmark."""
    r = run(argv, cwd)
    if r.code != 0:
        raise CommandFailed(f"exit {r.code}: {' '.join(map(str, argv))}\n{(r.stdout + r.stderr)[-2000:]}")
    return r


def spread(values: Sequence[float]) -> dict[str, float | int]:
    """Median with the quartiles around it. The quartiles are the honest part on a busy laptop."""
    if not values:
        raise ValueError("no values")
    if len(values) == 1:
        q1 = q3 = values[0]
    else:
        q1, _, q3 = statistics.quantiles(values, n=4, method="inclusive")
    return {"n": len(values), "median": statistics.median(values), "min": min(values), "q1": q1, "q3": q3}


def round_robin(jobs: dict[str, Callable[[], Run]], runs: int, warmup: int = 1) -> dict[str, list[Run]]:
    """Take one run of every job, then the next of every job: a noisy minute hits all of them alike."""
    got: dict[str, list[Run]] = {name: [] for name in jobs}
    for i in range(warmup + runs):
        for name, job in jobs.items():
            r = job()
            if i >= warmup:
                got[name].append(r)
    return got


def summarise(runs: Sequence[Run]) -> dict[str, dict[str, float | int] | None]:
    memory = [r.rss_bytes / 1e6 for r in runs if r.rss_bytes is not None]
    return {
        "wall_ms": spread([r.wall_ns / 1e6 for r in runs]),
        "cpu_ms": spread([r.cpu_ns / 1e6 for r in runs]),
        "rss_mb": spread(memory) if len(memory) == len(runs) else None,
    }
