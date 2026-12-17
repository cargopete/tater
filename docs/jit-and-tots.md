# The JIT and the runtime for tots

Two spikes live in this crate and are not part of the language yet: `--jit`, which compiles some
tato functions to machine code with [Cranelift](https://cranelift.dev), and `tato::tots`, a runtime
for very many very small actors. This page says how they work, what they measure, and how far each
is from something to build on.

## Spike or ready

Neither is ready for production. Part by part:

| Part | State | What is missing |
|---|---|---|
| Native code does what the interpreter does | Ready, for what it compiles | Nothing known |
| What the JIT compiles | Spike | Every value that needs a heap, and host calls. Real programs do not get faster yet |
| Compile speed | Spike | One core reaches a quarter of the target, and nothing is kept between runs (#24) |
| Mailboxes and work stealing | Close | A model checker for the memory orderings |
| Tots in tato programs | Missing | `tot`, `spawn` and `await` (#10). Today a tot is a Rust type |
| Tots that wait for the world | Missing | Timers, I/O and model calls |
| Tots that go wrong | Missing | Supervision, bounded mailboxes, a way to stop one that computes for ever |
| Sandboxing | Not tried | Wasm components are #34 |

## Against the targets

| Target | Measured | |
|---|---|---|
| Spawn in under 1 µs | 167 ns at the median, 542 ns at p99. 0.21% take longer than 1 µs | Met, for whoever spawns |
| | Until it runs: 70 ns on average if the tot that spawned it then ends, 1.6 µs if every worker is asleep | Missed for a sleeping runtime. The OS needs 1.4 µs of that to wake a thread |
| Over 1M tots on one machine | 1M in 84 MB, 100M in 8.0 GB, each of which then answered a message | Met |
| Over 1M lines/s, source to native | 1.05M on 18 threads, 0.25M on one | Only just met with every core, missed by far with one |

Apple M5 Pro (18 cores, 48 GB), macOS, rustc 1.98.1, medians. The machine was at least 90% idle before
and after each run, which matters: with other builds going, the last figure fell to 0.91M and the first
rose to 250 ns. Quiet runs differ too: another one reached 1.18M. To repeat them:

```sh
cargo bench --features jit --bench jit
TOTS=100000000 cargo bench --features jit --bench tots   # 8 GB; without TOTS, up to 10 million tots
```

## The JIT

Build with `--features jit`, then `tato run --jit` and `tato test --jit` use it. `tato jit <file>`
lists what compiled, and for the rest the reason and the place. It is opt-in because it takes a clean
release build from 6 s to 34 s and the binary from 1.1 MB to 4.0 MB, and needs rustc 1.97.

**What compiles.** A function whose parameters, result and locals are `Int`, `Bool`, `Unit` or enums
without payloads (machine states included), and that calls only functions like it. Its contracts are
compiled too. The interpreter runs everything else and hands over at each call it can. Native code
never calls back, so one interpreted callee keeps its callers interpreted.

That is little of a real program: 5 of 49 functions in `examples/nuthatch/indexer.tato`, 3 of 92 in
`examples/raft/raft.tato`, none in `examples/shop.tato` or `examples/events.tato`.

**How it works.** The checked AST is lowered to a small typed IR (`src/jit/ir.rs`), and that to
Cranelift's.

- A native function takes a context, the call depth and its arguments, and returns a value and a
  status. A failure is a non-zero status that every caller passes on: no signals, no unwinding.
- Native code records only which check failed, the call it is reported at, and the arguments. The
  diagnostic is built from those afterwards, and is the one the interpreter gives, byte for byte.
- Calls are counted as the interpreter counts them, so both hit the limit of 10,000 deep at the same
  one. A self tail call becomes a jump, and still counts.
- Functions share nothing while they compile, so code generation runs on every core.
- Cranelift's optimiser is off. It made code generation half as slow again, and none of the programs
  below any faster.

**How it is checked.** `tests/jit.rs` runs programs on both engines and compares the result, the
output, every test and every diagnostic: all programs in this repo, the edges written out by hand,
and random well-typed programs. For this page that was 20,000 random programs, which called native
code 707,013 times, without a difference. 19 mistakes made in the compiler on purpose, one at a time,
were each caught. CI runs the tests and 5,000 random programs on x86-64 and arm64 Linux, and on an arm64
Mac (`.github/workflows/native.yml`). An Intel Mac passed as well, but is too slow to have in CI.

**What it buys.** First `main` alone, contracts on. Then the whole `tato run`, which has to start a process
and to check and compile the program as well. The first four are in `benches/programs`.

| | `main` | Native | | `tato run` | `--jit` | | Functions native |
|---|---|---|---|---|---|---|---|
| `fib`: nothing but calls | 131 ms | 0.94 ms | 140x | 133 ms | 2.58 ms | 51x | 2 of 2 |
| `primes`: a loop with a division in it | 49.7 ms | 0.20 ms | 253x | 52.6 ms | 2.03 ms | 26x | 3 of 3 |
| `contracts`: one before and one after every call | 104 ms | 0.65 ms | 160x | 108 ms | 2.55 ms | 42x | 4 of 4 |
| `machine`: enums and matches | 109 ms | 0.26 ms | 422x | 113 ms | 2.27 ms | 50x | 6 of 6 |
| `examples/nuthatch/indexer.tato` | 3.7 ms | 3.8 ms | 1.0x | 6.47 ms | 6.52 ms | 1.0x | 5 of 49 |
| `examples/raft/raft.tato` | 137 ms | 136 ms | 1.0x | 148 ms | 146 ms | 1.0x | 3 of 92 |

A call from native code to native code takes 1.45 ns, and from Rust to native code and back 4.5 ns.

**What it costs.** A generated file of 100,000 lines, all of it in the subset:

| | One thread | 18 threads |
|---|---|---|
| Parse and check, always on one | 56 ms | 56 ms |
| Lower to IR | 12 ms | 5 ms |
| Generate code | 331 ms | 32 ms |
| Link | 2 ms | 2 ms |
| Source to native | 401 ms, 0.25M lines/s | 95 ms, 1.05M lines/s |

A program that fits on a screen compiles in 0.09 to 0.24 ms.

## Tots

**The model.** A tot is a state machine. It is handed a message, runs until it has none left to read,
and has no stack while it waits. That makes a parked tot one allocation of 56 bytes plus its state.
The price: a tot cannot stop in the middle of a function, so `await` in tato (#10) will have to be
compiled into states.

**How it works.**

- One word holds the mailbox and the scheduling state: nothing new, the newest message, parked, or
  closed. Only the sender that finds a tot parked queues it, so it is never queued twice, and the
  worker that runs it has it alone without a lock.
- A message is moved, never copied: the sender gives up the pointer and the receiver gets it.
- Each core has a worker with a queue of its own, and steals when that is empty. A tot woken by the
  one running goes next, while its message is still in cache, up to 16 times in a row. A turn ends
  after 128 messages.
- A worker that finds nothing looks around briefly and then sleeps. New work wakes one, unless another
  is looking already.
- `cx.arena()` is memory that is freed in one go when the tot ends.
- A tot ends when it says so, when it panics, or when nobody has its address any more. A panic ends
  that tot and no other.

**How it is checked.** `tests/tots.rs` covers order, lifetimes, panics, fairness and shutdown, and runs
rings, rallies and fork-join trees on one to many workers. Of 19 mistakes made in the runtime on
purpose it catches 18, and the last one under Miri, in 53 of 64 schedules. Without them Miri finds
nothing in eight schedules of every test. That is with tree borrows; with stacked borrows it objects
to `crossbeam-epoch` itself. CI runs the tests on the same machines as the JIT's, but not Miri.

**What it costs.**

| A million spawned in a row | 1 worker | 18 workers |
|---|---|---|
| By a thread | 17 ns | 160 ns |
| By a tot | 12 ns | 173 ns |
| Each by the one before, which then ends, until it runs | 30 ns | 70 ns |

With more workers a spawn costs more, because they compete for what is being spawned.

| All alive at once | Each, with its address | Peak memory | Spawned and parked in | All answered in |
|---|---|---|---|---|
| 1M tots, one number of state | 80 B | 84 MB | 0.14 s | 0.25 s |
| 1M, and 100 bytes in an arena | 627 B | 631 MB | 0.10 s | 0.33 s |
| 1M, running native tato code | 129 B | 134 MB | 0.14 s | 0.28 s |
| 10M, one number of state | 80 B | 816 MB | 1.32 s | 2.14 s |
| 100M, one number of state, run once | 80 B | 8.0 GB | 13.9 s | 24.6 s |
| 1M tokio tasks with an unbounded mailbox | 1437 B | 1514 MB | 0.54 s | 0.49 s |

A message from one tot to another takes 22 ns: allocate, send, wake, schedule, receive. 180 pairs on 18
workers exchange 232 million a second. Starting an OS thread takes 4.7 µs, and an empty tokio task 271 ns.

Tokio is there as a yardstick, not a rival: its tasks can wait anywhere, and do I/O.

**Known limits.**

- A tot that computes keeps its worker until it is done. One that it has just woken waits with it, even
  if other workers are idle.
- Mailboxes have no bound, and nobody is told when a tot panics: the next send fails.
- Parked tots that hold each other's addresses are never freed.
- The order in which messages from different senders arrive depends on timing. Results that do not
  depend on that order are the same on any number of workers, which is tested. `mock` does not exist
  yet, so the third criterion of #27 is open.
- The first byte in an arena costs about 550, the smallest chunk `bumpalo` allocates.
- A runtime leaves 2 KB per worker behind when it is dropped. A process is meant to have one.

## Next

1. Records in the JIT, passed as their fields, then `Text` and `List` in the tot's arena. Until then it
   has little to do in real programs.
2. `tot`, `spawn` and `await` (#10), compiled to states on this runtime.
3. Timers and I/O that arrive as messages, so that a tot can wait for a model.
4. Miri in CI, and a loom model of the mailbox and of falling asleep.

## Pure Wasm sandbox

With `--features wasm`, `tato::wasm::compile(source, entry)` checks the source and
emits a core Wasm module for one scalar entry and its reachable callees. The
module exports the entry with i64 parameters and an i64 result. Booleans are
0 or 1, payload-free enums use declaration-order tags, and Unit is 0.

This first slice has no host imports, WASI, or linear memory. It cannot access
files, tools or the network. Unsupported entries fail compilation rather than
falling back to the interpreter. Component interfaces and effectful host imports
remain future work. Arithmetic overflow, failed contracts and assertions trap;
Wasm traps do not yet carry the interpreter's source diagnostics. Hosts should
configure fuel or epoch interruption when executing untrusted code.

Run the three-engine and isolation tests with `cargo test --features wasm --test
wasm`. The ignored `instantiation_measurement` test reports Store plus instance
creation time and module size under wasmtime. Its linear-memory figure excludes
runtime allocations and is not a process-memory measurement. Run it with
`cargo test --release --features wasm --test wasm instantiation_measurement --
--ignored --nocapture`. There is no measured latency target yet; the native
1 µs spawn target is only a reference.
