"""What the numbers were measured on. No hostname, no user name, no paths: results are committed."""

import ctypes
import datetime
import os
import platform
import re
import resource
import subprocess
import sys
import time
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# A desktop drawing itself takes 5 to 10%.
GPU_CALM = 0.25


def ask(*argv: str) -> str | None:
    try:
        done = subprocess.run(argv, capture_output=True, text=True, timeout=30, cwd=ROOT)
    except OSError, subprocess.TimeoutExpired:
        return None
    return done.stdout.strip() if done.returncode == 0 and done.stdout.strip() else None


def hardware() -> dict[str, object]:
    if sys.platform == "darwin":
        memory = ask("sysctl", "-n", "hw.memsize")
        levels = int(ask("sysctl", "-n", "hw.nperflevels") or 0)
        clusters = [f"{ask('sysctl', '-n', f'hw.perflevel{i}.physicalcpu')} {ask('sysctl', '-n', f'hw.perflevel{i}.name')}" for i in range(levels)]
        return {
            "chip": ask("sysctl", "-n", "machdep.cpu.brand_string"),
            "model": ask("sysctl", "-n", "hw.model"),
            "cores": os.cpu_count(),
            "core_clusters": clusters,
            "memory_gb": round(int(memory) / 2**30) if memory else None,
            "os": f"macOS {platform.mac_ver()[0]}",
            "arch": platform.machine(),
        }
    cpuinfo = Path("/proc/cpuinfo").read_text() if Path("/proc/cpuinfo").exists() else ""
    name = re.search(r"model name\s*:\s*(.+)", cpuinfo)
    pages = os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE")
    return {
        "chip": name.group(1) if name else platform.processor() or "unknown",
        "model": "GitHub-hosted runner" if os.environ.get("GITHUB_ACTIONS") else None,
        "cores": os.cpu_count(),
        "core_clusters": [],
        "memory_gb": round(pages / 2**30),
        "os": f"{platform.system()} {platform.release()}",
        "arch": platform.machine(),
    }


def busy_ticks() -> int:
    """CPU time the whole machine has spent since boot, over all cores, in clock ticks."""
    if sys.platform != "darwin":
        user, nice, system, _idle, _iowait, irq, softirq, *_ = map(int, Path("/proc/stat").read_text().splitlines()[0].split()[1:])
        return user + nice + system + irq + softirq
    lib = ctypes.CDLL(None)
    lib.mach_host_self.restype = ctypes.c_uint32
    # HOST_CPU_LOAD_INFO: user, system, idle and nice, in counters that wrap at 32 bits.
    ticks, count = (ctypes.c_uint32 * 4)(), ctypes.c_uint32(4)
    if lib.host_statistics(lib.mach_host_self(), 3, ticks, ctypes.byref(count)) != 0:
        raise OSError("host_statistics failed")
    user, system, _idle, nice = ticks
    return user + system + nice


def gpu_time() -> dict[str, int]:
    """Nanoseconds of GPU time per client so far. Empty where the system does not say.

    Apple's GPU shares the memory bus, so a model server next door slows allocation-heavy rows without using a core.
    """
    if sys.platform != "darwin":
        return {}
    clients = ask("ioreg", "-r", "-d", "1", "-w", "0", "-c", "AGXDeviceUserClient") or ""
    parts = re.split(r"<class AGXDeviceUserClient, id (\w+)", clients)
    return {who: sum(map(int, re.findall(r'"accumulatedGPUTime"=(\d+)', text))) for who, text in zip(parts[1::2], parts[2::2], strict=True)}


@dataclass(frozen=True)
class Load:
    cores: float
    gpu: float | None

    def calm(self, limit: float) -> bool:
        return self.cores < limit and (self.gpu or 0) < GPU_CALM

    def __str__(self) -> str:
        return f"{self.cores:.2g} cores" + ("" if self.gpu is None else f" and {self.gpu:.0%} of the GPU")


class Neighbours:
    """What everything else on the machine kept busy, on average, since this was made."""

    def __init__(self) -> None:
        self.before = self.read()

    @staticmethod
    def read() -> tuple[dict[str, int], float, int, float]:
        gpu = gpu_time()
        mine = [resource.getrusage(who) for who in (resource.RUSAGE_SELF, resource.RUSAGE_CHILDREN)]
        return gpu, time.monotonic(), busy_ticks(), sum(u.ru_utime + u.ru_stime for u in mine)

    def load(self) -> Load:
        (gpu0, t0, busy0, mine0), (gpu1, t1, busy1, mine1) = self.before, self.read()
        busy = (busy1 - busy0) % 2**32 / os.sysconf("SC_CLK_TCK")
        # Client by client: one that exits takes its time with it, and that must not cancel another's work.
        # A client that came and went in between is missed.
        gpu = sum(spent - gpu0.get(who, 0) for who, spent in gpu1.items()) / 1e9 / (t1 - t0) if gpu1 else None
        return Load(max(0.0, (busy - (mine1 - mine0)) / (t1 - t0)), gpu)


def undisturbed[T](job: Callable[[], T], limit: float | None, say: Callable[[str], None]) -> tuple[T, Load]:
    """Run `job` until everything else used fewer than `limit` cores meanwhile, and hardly any GPU. Says how much it was.

    The job's own result plays no part in the decision, so this cannot pick a flattering run.
    """
    while True:
        calm, warned = 0, False
        # Three calm samples in a row: the gap between two builds is not a quiet machine.
        while limit is not None and calm < 3:
            before = Neighbours()
            time.sleep(2)
            load = before.load()
            calm = calm + 1 if load.calm(limit) else 0
            if calm == 0 and not warned:
                warned = True
                say(f"waiting: something else is using {load}")
        during = Neighbours()
        result = job()
        load = during.load()
        if limit is None or load.calm(limit):
            return result, load
        say(f"disturbed: something else used {load}; once more")


def now() -> str:
    return datetime.datetime.now(datetime.UTC).isoformat(timespec="seconds")


def tato_commit() -> str | None:
    """The commit under test, marked if the compiler sources differ from it."""
    head = ask("git", "rev-parse", "--short", "HEAD")
    if head is None:
        return None
    dirty = ask("git", "status", "--porcelain", "--", "../src", "../Cargo.toml", "../Cargo.lock")
    return f"{head}-dirty" if dirty else head
