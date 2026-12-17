#!/usr/bin/env python3
"""Measure 100 raft edits, including the scenario before its first output."""
import argparse
import json
import math
from pathlib import Path
import queue
import subprocess
import tempfile
import threading
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, default=Path('target/release/tato'))
    parser.add_argument('--timeout', type=float, default=30)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    source = (root / 'examples/raft/raft.tato').read_text()
    anchor = '  print_lines(c.trace, 0);'
    assert source.count(anchor) == 1
    events = queue.Queue()

    def read(stream, kind):
        for line in stream:
            events.put((time.perf_counter_ns(), kind, line.rstrip()))
        events.put((time.perf_counter_ns(), 'closed', kind))

    def wait(marker):
        deadline = time.monotonic() + args.timeout
        while True:
            try:
                stamp, kind, line = events.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty as error:
                raise RuntimeError(f'timed out waiting for {marker}') from error
            if kind != 'stdout':
                raise RuntimeError(f'{kind}: {line}')
            if line == marker:
                return stamp

    with tempfile.TemporaryDirectory(prefix='tato-watch-bench-') as tmp:
        path = Path(tmp) / 'raft.tato'

        def write(index):
            # Keep source offsets stable, and alter only main's body.
            changed = source.replace(anchor, f'  io.print("watch-{index:03d}");\n{anchor}')
            pending = path.with_suffix('.tmp')
            start = time.perf_counter_ns()
            pending.write_text(changed)
            pending.replace(path)
            return start

        write(0)
        child = subprocess.Popen([str(args.binary.resolve()), 'run', '--watch', str(path)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, bufsize=1)
        try:
            for stream, kind in [(child.stdout, 'stdout'), (child.stderr, 'stderr')]:
                threading.Thread(target=read, args=(stream, kind), daemon=True).start()
            wait('watch-000')
            samples = []
            for index in range(1, 101):
                # Wait until the previous run returns before applying the next edit.
                wait('=> Ok(())')
                start = write(index)
                first = wait(f'watch-{index:03d}')
                elapsed = (first - start) / 1_000_000
                samples.append(elapsed)
                print(json.dumps({'edit': index, 'write_ns': start, 'output_ns': first, 'latency_ms': elapsed}), flush=True)
            ordered = sorted(samples)
            print(json.dumps({'edits': len(samples), 'p50_ms': ordered[math.ceil(.50 * len(samples)) - 1], 'p95_ms': ordered[math.ceil(.95 * len(samples)) - 1]}))
        finally:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()


if __name__ == '__main__':
    main()
