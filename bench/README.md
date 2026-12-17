# tato-bench

tato against Python, TypeScript and Rust, on the headline numbers that can be measured today: compile
throughput, startup, task spawn, and how often a model writes a program that compiles and works first try.

```sh
./run.sh                       # everything, into out/latest.json and out/latest.md
./run.sh --fast                # a small subset: proves the harness works, not for quoting
./run.sh --only compile spawn  # some of the suites
./run.sh --quiet 1             # for quoting: repeats a suite if anything else used a core or the GPU meanwhile
```

You need Python 3.14, Node 26, Rust, and network access for the first run. `run.sh` installs the pinned
checkers inside `bench/` and builds tato. Scoring the recorded programs needs no model, no key and no network.

**Latest full run: [results/2026-12-15-m5-pro.md](results/2026-12-15-m5-pro.md)**, rendered from the JSON
next to it.

## What is measured

**Compile throughput.** One generated program in four languages: records, sum types, exhaustive matches and
calls between units, at 10,000 and 100,000 lines of tato. All four versions must print the same answer before
anything is timed. Every checker runs cold, parses and type-checks, and emits nothing it can avoid. Lines are
non-blank lines of that language's own version.

**Startup.** Time to print one line, next to an empty process as the floor. Rust and TypeScript also start
from what they compiled earlier. A second table charges every language for checking its types on the way,
which `tato run` always does.

**Task spawn.** Batch (spawn many, await all), round trip (spawn one, await it, repeat) and peak memory with a
million tasks alive. tato has no numbers here yet, because `tot` does not parse. The harness asks `tato check`
on every run and prints the answer. On macOS, asyncio's round trip is mostly its event loop polling kqueue.

**First-try programs.** 40 tasks, each with an interface and hidden tests. Both come from one neutral notation
(`task.toml`), so no language gets a friendlier signature or an easier test. The model gets one attempt: no
tools, no compiler output, no retry. The reply is compiled as written, then compiled and run again with the
tests appended. Every task has a reference solution in all four languages that has to pass the same gate,
so a failure belongs to the program and not to the task.

## Read this before quoting a number

- **This compares front ends.** No checker here generates code, and tato's has less to do than the others: no
  generics, traits, closures or modules. Nothing here says how fast tato programs run.
- **The corpus is synthetic.** It is one shape of code, repeated. Real projects have imports and dependencies.
- **The tasks were written by this project** and stay inside what tato can express: integers, text, lists,
  records and sum types. Anything that needs a library, floats or I/O is missing, and there the other three
  would win by default.
- **tato prompts carry a one-page language guide,** because no model has seen tato in training. The others get
  none. The guide is the larger part of tato's input tokens. Input counts also include whatever the recording
  CLI wraps around a prompt, which is the same for every language.
- **The hard tier came later.** Both models passed every core task in every language, which separates nothing,
  so ten harder tasks were added. One clause of the guide (`else if` chains work) was added after a
  two-program trial of the recorder. Neither the guide nor any recorded prompt has changed since.
- **One attempt per cell, one provider.** The intervals are 95% Wilson intervals, and they are wide. Fix
  rounds, cost in money and the speed of the solutions are not measured.
- **A laptop is a noisy place.** Commands take turns, so a busy minute hits all of them alike, and tables show
  medians with quartiles. The first paragraph of the results says how much everything else on the machine
  kept busy. `--quiet` decides on that alone, never on the timings. It watches the GPU too, because that shares
  the memory: with a local model answering, node's promise batch took 156 ns instead of 121.

## Recording a model

```sh
./record.sh MODEL                                             # with the `claude` CLI
.venv/bin/python -m tatobench record --model ID -- COMMAND    # with anything that reads a prompt on stdin
```

Every call uses tokens on the account behind the command. Replies go to `authoring/samples/ID.jsonl` with the
model id, the date and a digest of the prompt, and they are kept whatever they are. Only missing programs are
requested, so an interrupted recording continues where it stopped. Change a prompt and the report counts the
samples that no longer match it, until you record them again.

## Adding a task

Create `authoring/tasks/NAME/` with a `task.toml` (copy a neighbour) and `solution.{tato,py,ts,rs}`. The
solutions contain functions only; the harness puts the generated types in front. Then run what CI runs:

```sh
.venv/bin/ruff format --check . && .venv/bin/ruff check . && .venv/bin/mypy --strict tatobench
.venv/bin/python -m unittest discover -t . -s tests
```

### Edit-to-output latency

Build with `cargo build --release --features jit`, then run
`python3 bench/watch.py > /tmp/tato-watch.jsonl`. The script copies
`examples/raft/raft.tato` into a temporary directory, starts one watch process,
and performs 100 atomic saves changing only `main`. Each edit prints a unique
marker after the Raft scenario, before its trace. Timing starts before writing
the replacement file and ends when the reader receives that first output.
The script waits for each run to finish before the next edit, records monotonic
write/output timestamps and latency for every edit, and reports nearest-rank
p50 and p95. The initial cold run is excluded. It leaves the repository fixture
untouched and terminates the child even on timeout or diagnostics.

The recorded run in `watch-results.jsonl` measured p50 **154.405417 ms** and
p95 **217.884375 ms** on macOS with the release JIT build (100 edits). This
misses the 50 ms target. The measurement includes the Raft simulation before
its first output; the current scalar JIT leaves the record/list-heavy simulation
interpreted. Code generation is cached, but lowering and linking still run on
each save. These numbers are an end-to-end result, not a compiler-only timing.
