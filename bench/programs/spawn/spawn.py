"""spawn.py <task|thread> <batch|roundtrip|parked> <n> <reps>

batch      spawn n, then await them all; ns per task, once per rep
roundtrip  spawn one, await its result, n times over; ns per round trip, once per rep
parked     spawn n that all block on a gate, then exit while every one of them is live
"""

import asyncio
import json
import os
import sys
import threading
import time
from collections.abc import Awaitable, Callable

WARMUP = 3


def expect(total: int, n: int) -> None:
    if total != n * (n - 1) // 2:
        raise SystemExit(f"lost work: {total} for n={n}")


async def number(i: int) -> int:
    return i


async def task_batch(n: int) -> int:
    tasks = [asyncio.create_task(number(i)) for i in range(n)]
    total = 0
    for task in tasks:
        total += await task
    return total


async def task_roundtrip(n: int) -> int:
    total = 0
    for i in range(n):
        total += await asyncio.create_task(number(i))
    return total


async def task_parked(n: int) -> None:
    gate = asyncio.Event()
    started = 0

    async def wait() -> None:
        nonlocal started
        started += 1
        await gate.wait()

    tasks = [asyncio.create_task(wait()) for _ in range(n)]
    while started < n:
        await asyncio.sleep(0)
    finish_parked(len(tasks))


async def thread_batch(n: int) -> int:
    results = [0] * n

    def work(i: int) -> None:
        results[i] = i

    threads = [threading.Thread(target=work, args=(i,)) for i in range(n)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    return sum(results)


async def thread_roundtrip(n: int) -> int:
    results = [0] * n

    def work(i: int) -> None:
        results[i] = i

    for i in range(n):
        thread = threading.Thread(target=work, args=(i,))
        thread.start()
        thread.join()
    return sum(results)


async def thread_parked(n: int) -> None:
    gate = threading.Event()
    ready = threading.Semaphore(0)

    def wait() -> None:
        ready.release()
        gate.wait()

    for _ in range(n):
        threading.Thread(target=wait, daemon=True).start()
    for _ in range(n):
        ready.acquire()
    finish_parked(n)


def finish_parked(n: int) -> None:
    print(json.dumps({"live": n}), flush=True)
    os._exit(0)


async def timed(work: Callable[[int], Awaitable[int]], n: int, reps: int) -> list[float]:
    out = []
    for rep in range(WARMUP + reps):
        start = time.perf_counter_ns()
        total = await work(n)
        elapsed = time.perf_counter_ns() - start
        expect(total, n)
        if rep >= WARMUP:
            out.append(elapsed / n)
    return out


async def main() -> None:
    kind, mode, n, reps = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
    if mode == "parked":
        await {"task": task_parked, "thread": thread_parked}[kind](n)
        return
    work = {
        ("task", "batch"): task_batch,
        ("task", "roundtrip"): task_roundtrip,
        ("thread", "batch"): thread_batch,
        ("thread", "roundtrip"): thread_roundtrip,
    }[kind, mode]
    print(json.dumps({"ns": await timed(work, n, reps)}))


asyncio.run(main())
