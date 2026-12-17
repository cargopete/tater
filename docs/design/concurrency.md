# Concurrency for ordinary functions

Status: proposed design (issue [#139](https://github.com/cargopete/tato/issues/139)). Nothing in this
document parses or runs yet. It is the shared design the implementation issue
[#116](https://github.com/cargopete/tato/issues/116) asks for, and it uses the syntax, effects and
replay rules that already exist or are planned in the linked issues.

## Summary

tato gets **one** concurrency model, not two. Plain functions and `tot`s (#10) are built from the same
pieces:

- a **scope** owns every task started inside it; no task outlives its scope;
- **tasks** are started with `spawn` and joined with `await`, and return a typed value;
- **channels** (`Chan<T>`) are the only way to communicate between tasks;
- **cancellation** and **timeouts** are part of the scope, and are cooperative at suspension points;
- underneath, every task and every `tot` is a state machine running on `src/tots` (#27);
- `par` (#28) is a data-parallel form of the same task group, restricted to pure, non-suspending work;
- under `--record` / `--replay` (#91) the runtime uses a deterministic scheduler, so concurrent
  programs replay byte for byte.

Effects stay declared and transitively checked. Spawning a task is not a way to hide an effect.
`rule ... forbid effect` reaches through `spawn` and `scope` the same way it reaches through a call.

## Tasks and scopes

Target syntax (it does not parse yet):

```tato
fn fetch(url: Text) -> Text uses {net} {
  match net.post(url, "GET") {
    Ok(body) => body,
    Err(e) => "",
  }
}

fn main() -> Unit uses {net, io} {
  let out = scope {
    let a = spawn fetch("http://localhost:1/a");
    let b = spawn fetch("http://localhost:1/b");
    io.print(await a);
    io.print(await b);
    ()
  };
  out
}
```

Rules, all checked at compile time:

1. **`spawn f(args)` is only allowed inside a scope.** A `spawn` in a function body outside a `scope`
   block is an error. `scope` is an expression: its value is the value of its body.
2. **Every handle is used.** A handle that is neither awaited nor cancelled is an error that names
   the binding. The same rule applies to task handles and tot handles (#58).
3. **A handle cannot escape its scope.** It is not a first-class value of the surrounding function:
   it cannot be returned, stored in a list or record, or passed to another function or channel. So
   when a scope returns, every task it started has ended. “A task that outlives its scope” is
   impossible by construction and rejected by the checker if attempted.
4. **`await h`** waits for the task started by `spawn` and yields its `T`. A task signature is an
   ordinary `fn f(...) -> T uses {...}`; `T` is its result type. If the task failed (a failed
   contract, `todo`, arithmetic error or cancellation), `await` does not produce a value: the
   enclosing scope is cancelled and fails with that error.
5. **First failure cancels siblings.** If a task ends with an error, every still-running task in the
   same scope is cancelled. The scope waits until all of them have ended before it unwinds with the
   error. Nested scopes cancel innermost first. If more than one task fails before cancellation takes
   effect, the reported failure is the one with the lowest spawn ordinal. Cancellation requests are
   delivered in reverse spawn order. Under deterministic mode this order is fixed (see below).
6. **Scopes nest.** A task may open a scope of its own. Cancellation of an outer scope propagates to
   all inner scopes.

A scope is the task group of MoonBit’s async design and the structured rule of #58. There is no
detached spawn, no global task table and no way to leak work past the block that created it.

## Channels

Target syntax:

```tato
let c: Chan<Int> = chan.new();
chan.send(c, 1);
let x: Option<Int> = chan.recv(c);
chan.close(c);
```

- `Chan<T>` is a typed, cloneable handle. Sending moves a value; tato values are immutable trees with
  no references, so no value can be shared mutably across tasks.
- `chan.new()` is unbounded; `chan.bounded(n)` blocks a sender when `n` messages are queued
  (backpressure). A bounded channel holds at most `n` in flight, and `n > 0` is checked when the
  capacity is a constant.
- `chan.send(c, x)` delivers `x`; after `chan.close(c)` it is a runtime error (or an `Err` from a
  `try_send` variant; see the follow-up). Messages from one sender to one channel arrive in send
  order. Messages from different senders are ordered in an implementation-defined way that only
  deterministic mode fixes.
- `chan.recv(c) -> Option<T>` suspends until a message arrives, or returns `None` once the channel is
  closed and empty. `chan.close` wakes every waiter; receivers drain what was already sent.
- Channels are language primitives, not host bindings. They are not effects and do not require a
  `uses` clause: they cannot reach the outside world, file descriptors or the clock, and they are
  part of the deterministic semantics. `io`, `net`, `time`, `think` and user effects stay the only
  entries in `uses`.
- A channel whose last handle is dropped is closed. Closing is idempotent.

`select` (wait on several channels at once) is deliberately left out of the first slice. When it is
added it must take a deterministic rule for ties, such as declaration order, so replay needs no
schedule log.

## Cancellation and timeouts

Cancellation is cooperative and only observed at **suspension points**: `await`, `chan.recv`,
`chan.send` on a full channel, `time.sleep`, an in-flight effect call, and the end of a scope.
A pure loop or recursive computation runs to completion; tato does not kill threads and does not
interrupt a task mid-expression, which is the same limit `src/tots` has today (a tot that computes
holds its worker until it is done).

The language exposes two time constructs, both behind the existing `time` effect:

```tato
fn wait() -> Unit uses {time} {
  time.sleep(50)
}

fn bounded() -> Option<Text> uses {time, net} {
  timeout(500) {
    let t = spawn fetch("http://localhost:1/slow");
    await t
  }
}
```

- `time.sleep(ms: Int) -> Unit` requires `uses {time}`. It is an effect call, so it is recorded and
  replayed like any other effect.
- `timeout(ms: Int) { ... } -> Option<T>` runs its block as a child scope and yields `Some(value)` if
  the block finishes before the deadline, or `None` if the deadline fires first. On timeout the child
  scope is cancelled and the block still waits for its children to end before returning `None`.
  A block with no suspension points cannot be interrupted by its deadline; the timeout fires only
  at the next suspension point (or never, if there is none).
- Cancelling a scope sends cancellation to every live task in reverse spawn order, recursively
  cancelling nested scopes. A cancelled task returns from its pending suspension with cancellation,
  drops its state and arena, and is joined by its parent scope. It does not run destructors that
  can block: tato has no user destructors.

Timers live in the runtime, not in a host thread per wait. A timer is a message scheduled for a
deadline on the same scheduler; when no task is runnable, the clock advances to the earliest
deadline. In deterministic mode the clock is virtual, so sleeping costs nothing and the same
deadline always fires in the same place.

## Effects, rules and contracts

Effect checking is already transitive over the call graph (`src/check.rs`). Concurrency adds three
call-graph edges, and nothing else changes:

| Construct | Effect of the construct |
|---|---|
| `scope { ... }` | union of the effects of its body and of every task body spawned inside it |
| `spawn f(args)` | all effects `f` can reach, transitively |
| `await h` | none besides the task’s effects already counted at the spawn |
| `timeout(ms) { ... }` | `time` plus the effects of the block |
| `time.sleep(ms)` | `time` |
| channel operations | none |

Consequences:

- **No effect laundering through tasks.** If `f` calls `net.post` and `g` spawns `f`, then `g` must
  declare `uses {net}` unless the `net` call is reachable only through some other path that already
  fails E0301. Missing it is the existing E0301, with the call chain extended to show
  `g` -> spawn `f` -> `net.post`. A task body is checked like a function body: its signature must
  declare what its own body uses, and its caller must declare what the task transitively uses.
- **Rules reach through concurrency.** `rule "core is pure": forbid effect net in "raft_*"` rejects
  a `raft_*` function that spawns a task reaching `net`, with the same E0601 diagnostic and the
  chain naming the spawn site. A rule can also forbid `time`, which rules out `timeout` and
  `time.sleep` in the matched functions. There is no per-task exception: `uses` is the only way to
  grant an effect.
- **Contracts stay effect-free.** Existing check that `requires`/`ensures` cannot call effectful
  code extends to `spawn`, `scope`, `timeout` and `time.sleep`: a contract clause containing any of
  them is an error, because contracts must be evaluable whenever they run, including inside a task.
- **`par` requires purity.** The body of `par map`/`par fold` (#28) must have no effects at all
  (not even `time` or `io`), may not spawn tasks or open a scope, and may not suspend. This is
  checked statically, so parallel workers never touch the effect boundary, the journal or the
  clock.
- **Machines and `never` properties.** A machine state belongs to one task or tot. Since tasks share
  no mutable state, only channels carry values between them, and messages are moved, a `never`
  property proved for a machine is still local and is not weakened by concurrency. Handoffs between
  cooperating tots remain typed messages and can be modelled as channel payloads.

## Mapping onto `src/tots`

There is one runtime: the work-stealing green-task runtime in `src/tots` (#27). Nothing here adds a
thread pool, `tokio`, or a second scheduler.

**A task is a tot.** The existing `Tot` trait is a state machine resumed with messages:
`receive` handles one message and returns `Continue` or `Stop`; a parked tot has no stack and costs
56 bytes plus its state (`docs/jit-and-tots.md`). A task uses the same representation:

- its state is the lowered continuation of its function body plus its arena;
- its messages are internal `Resume` / `Deliver` / `Cancel` commands, never user-visible values;
- its result is sent back to the scope as one final message;
- it ends when the body returns, fails or is cancelled, freeing state and arena in one go.

**Suspendable functions are lowered to states.** `docs/jit-and-tots.md` already says that `await` in
tato will have to be compiled into states because a tot cannot stop in the middle of a function.
This design makes that the single rule for both tots and plain functions:

- a function is *suspendable* if it contains `await`, `chan.recv`, a possibly blocking
  `chan.send`, `time.sleep`, `timeout`, or a call to a suspendable function;
- a suspendable function is lowered to a state machine, one state per suspension point, with live
  locals stored in the task’s arena;
- a non-suspendable function is unchanged: today’s interpreter call, or native code after the JIT
  (#25). It can be called from a task without suspending, and is eligible for `par` and the JIT.

The interpreter and the JIT share the lowering so there is one notion of a suspension point. The
first slice can run suspendable functions with explicit continuation frames in the interpreter; the
JIT lowers the same functions into the same state layout once #25/#27 reach it.

**A scope is a supervisor tots on the same runtime.** A scope frame owns the `Addr` of each child
task, spawns them in body order, waits for completion, and implements rules 4–5: on the first
failure it sends cancellation to live children in reverse spawn order, keeps joining until none are
live, then unwinds with the failure. Because the frame holds the only handles and handles cannot
escape, structured concurrency is enforced by the type/check rules and mirrored by the runtime.
Nested scopes are nested supervisors; cancelling a parent reaches children through the same path.

**Channels are mailboxes with a wait list.** A channel is a queue of moved values plus sender and
receiver waiters. `send` queues or wakes a receiver; `recv` takes a value or parks. Bounded channels
park senders when full and wake them when a receive makes room. Each wake is a message to the
parked task’s `Addr`, so channel wakeups use the existing mailbox protocol and are covered by the
overall runtime, not by a second mechanism. `tato::tots` today has unbounded mailboxes and no
supervision; #116/#27 add bounded waiting, cancellation and group join to it.

**Scheduling.** Live runs use the existing work-stealing workers: a scope’s tasks spread across
cores, a woken task can run next on the same worker, and spawn costs the already-measured ~170 ns
per `docs/jit-and-tots.md`. Record/replay runs use a deterministic single-worker mode of the same
runtime (below). Mailbox ordering, moving messages without copying, per-task arenas and the
panic-per-tot boundary are all reused as they are.

**`par` (#28) is a fork-join on the same workers.** `par map` splits the input into chunks, runs the
pure non-suspending body on workers of the same runtime, and writes each result into a slot indexed
by input position. Results are therefore in input order on any number of workers, and no channel or
scope is needed inside the body. SIMD lowering is a JIT concern and orthogonal to scheduling; the
purity check above is what makes it safe to share the workers with tasks and tots.

**Tots are the agent face of the same model.** A `tot` (#10) is a long-lived state machine with a
typed mailbox and methods that run on messages. It shares `spawn`/`await`, scopes, channels,
cancellation and the runtime with plain tasks. The difference is lifetime and shape: a task is a
one-shot function call that yields a value through a handle; a tot is an actor declared with
`tot`, may keep state between messages, and may bind a `machine` as its protocol. `spawn` starts
either one, and both obey the same scope rule. There is no separate actor runtime and no separate
async runtime.

## Determinism and record/replay

Two different guarantees are worth separating.

**Schedule-independent results.** The typed result of a scope does not depend on which worker ran
what, provided the program itself does not depend on message arrival order. Each task gets its own
result through its handle; channels preserve per-sender FIFO; `par` returns input-ordered results;
values are not shared mutably. Where two senders race to write to one channel, or a receive races a
timeout, the program has asked for an order and the result may differ between live runs — that is
semantic nondeterminism, not scheduler leakage. Live runs do not promise a fixed interleaving.

**The replay rule.** `--record <file>` and `--replay <file>` (#91) make a run reproducible by
choosing a deterministic schedule, not by recording one:

1. Both `--record` and `--replay` run tasks on **one logical worker** of `tato::tots`, with a
   deterministic scheduler. Ready tasks are kept in a FIFO queue ordered by a stable **task id**:
   the root is `0`, and a task spawned inside task `p` gets `p.n`, where `n` is the zero-based
   order of `spawn` calls actually executed by `p`. A task id depends only on the task’s own
   execution, never on scheduling, so the same program produces the same ids on every run.
2. In deterministic mode the scheduler runs the first ready task until it suspends or finishes, and
   resumes it in that same order. There is no work stealing, no turn-based interleaving between
   workers and no timing-dependent jump.
3. Effect calls go through the existing single effect boundary (`src/interp.rs` today, the host
   boundary after #91). Each call gets the next **global sequence number** in the order the
   deterministic scheduler executes it. Under `--record` the journal appends one entry per call:
   sequence number, task id, per-task call index, binding or extern name, encoded arguments, encoded
   result. That is the #91 format extended with the task id; the header carries the format version.
4. Under `--replay` the host is not called and the clock is not read. Effect number `i` is served
   from journal entry `i`. A different name, different arguments, a different task id or running
   past the end is the #91 diagnostic, extended to name the task id as well as the sequence number.
   `io.print` still prints, in sequence order, so stdout is byte-identical.
5. Timeouts and sleeps use **virtual time** under deterministic mode. `time.sleep(ms)` advances the
   virtual clock by `ms` when no ready task can run; timers fire in deadline order, ties broken by
   creation order (then task id). `time.now()` is an effect and returns its recorded value. Because
   timer firing depends only on virtual deadlines and deterministic task order, timer-vs-task races
   replay without any extra log entries.
6. Cancellation and scheduler events are not journal entries: given the same task ids and effect
   results, cancellation order and joins are deterministic by rules 1–3.

This means a `--record` run is sequential in wall-clock terms even if the same program runs tasks in
parallel live. That is the deliberate price for making recording need no schedule log and for
keeping #91’s one-line-per-effect format intact. Programs that need live parallelism run without
`--record`; programs that need an exact trace run under `--record`/`--replay`. A later extension
could record a completion-order log under the parallel scheduler, but it is not needed for the
first implementation and is not assumed by any acceptance criterion here.

Consequences for the acceptance criteria: #91’s existing tests (byte-identical replay, `time.now`
stable under replay, edited argument and truncated journal diagnostics, `--record` and `--replay`
together a usage error) apply unchanged to concurrent programs; and #116’s fetch-N-URLs example
returns results in input order in both live and recorded runs, so its recorded output equals its
live output.

## Relation to the other concurrency issues

| Issue | What it is | How this design relates |
|---|---|---|
| [#10](https://github.com/cargopete/tato/issues/10) Tots: first-class spawnable agents | `tot`, `spawn`, `await`, typed handoffs, models as protocol | Same `spawn`/`await` and the same state-machine lowering. #10’s first slice (sequential interpreter) is the single-worker, deterministic case of this model. Tots remain the agent abstraction; tasks add one-shot functions and channels. |
| [#27](https://github.com/cargopete/tato/issues/27) Tots runtime: green threads, work stealing, a million tots | The engine in `src/tots` | This design is built directly on it: tasks and tots are state machines on its workers, messages move values, arenas free per task. #27’s missing pieces (bounded mailboxes, supervision, cancellation) are extended here, not replaced. |
| [#28](https://github.com/cargopete/tato/issues/28) `par` and SIMD | Data parallelism over cores and lanes | `par` is a pure, non-suspending fork-join on the same workers, output in input order; shares the effect/rule checker and JIT. It never touches the effect boundary or journal, so determinism is immediate. |
| [#58](https://github.com/cargopete/tato/issues/58) Scoped tots: no tot outlives its spawer | Structured lifetime rules for tots | This design generalizes the same scope, handle-used, and sibling-cancellation rules to every task. One `scope` construct and one set of compile errors cover both tots and plain functions; #58’s deterministic cancellation order is the same rule. |
| [#116](https://github.com/cargopete/tato/issues/116) stdlib concurrency: tasks, channels and timeouts on tots | Implementation umbrella for this design | #116 implements this document on the #27 runtime and reuses `src/tots`. Its acceptance criteria are the first implementation slice. |
| [#91](https://github.com/cargopete/tato/issues/91) Record and replay at the effect boundary | Journal format and CLI flags | Deterministic mode defines how concurrent effect events are ordered: one worker, stable task ids, one global sequence, virtual time. The journal format gets the task id field described above. |

## Test plan

The implementation is tested at four levels; each item names where it will live.

**1. Checker tests (`tests/lang.rs` style, `check` diagnostics):**
- `spawn` outside a `scope` is rejected with an explain page.
- A handle that is neither awaited nor cancelled is rejected and the error names the binding.
- Returning, storing or passing a handle out of its scope is rejected.
- Missing `uses` for an effect reached through `spawn` is E0301 and the call chain names the spawn
  site; `rule ... forbid effect` through `spawn` is E0601 and likewise names it.
- `requires`/`ensures` containing `spawn`, `scope`, `timeout` or `time.sleep` is rejected.
- `par` body with any effect, spawn or suspension is rejected; pure body is accepted.
- Channel type errors (`send` value type vs `Chan<T>`, `recv` result type) get diagnostics and
  fix-its like existing type errors.
- Every new diagnostic code has a `docs/explain/<code>.md` page and a fix-it test.

**2. Behaviour tests (`tests/concurrency.rs`, `#![cfg(feature = "tots")]`):**
- Many tasks joined in a scope return their values through their handles, including nested scopes.
- Per-sender FIFO on a channel; a closed channel drains then returns `None`; last-handle drop closes.
- A bounded channel with one slot applies backpressure and preserves order.
- First task failure cancels siblings; the scope waits for all children to end before returning the
  error; cancelled tasks never deliver results. Repeat 1,000 times over 1, 2, 4 and 8 workers and
  assert no task is live after the scope returns (`rt.live()`, `rt.wait_quiet()`).
- Cancellation is observed at suspension points and not inside pure recursion.
- `timeout` returns `Some` for a fast task, `None` for a slow one, cancels the child scope, and does
  not interrupt a non-suspending body.
- The same tests run under Miri on one worker with reduced sizes, matching `tests/tots.rs`.

**3. Determinism and replay tests (with #91):**
- Record the #116 fetch-N-URLs example against a local host serving a fixed set of responses; replay
  with no host and no network; stdout and exit code are byte-identical.
- The same example run live returns the N results in input order and prints the same bytes as the
  replay.
- `time.now()` and `time.sleep`/`timeout` inside concurrent tasks replay to the same values, output
  and duration-independent outcome; a timeout racing a task takes the same branch on every replay.
- Task scheduling order itself is stable: a scope with tasks that print at suspension points gives
  the same output over many runs of `--record`.
- Editing an argument in one task’s effect call fails replay with the sequence number, task id,
  recorded call and attempted call; truncating the journal fails at the first missing entry with the
  same diagnostic class.
- Repeat the whole record/replay suite on x86-64 and arm64 in CI (`native.yml`), as #91 requires.

**4. Runtime and JIT parity:**
- Interpreter vs JIT (`tests/jit.rs`): after suspendable-function lowering, run the same scope,
  channel and cancellation programs on both engines and compare values, output and diagnostics byte
  for byte, as `tests/jit.rs` does today for sequential programs.
- Stress: randomly generated scope trees with mixed spawn/await/cancel/channel operations run on
  1–8 workers checking structured invariants (no orphan, no lost wakeup, join-before-return); Miri on
  small trees. Add a loom model of bounded-channel wakeups alongside the existing mailbox model.
- Measurement: spawn/join latency and peak RSS for a scope of 1M tasks against `src/tots`’ current
  numbers; no target is claimed until measured in the repo.
- `par map` gets its own speed-up and instruction-inspection tests in #28.

## Follow-ups

Every slice below is tracked by an already-open issue; this document does not create new work
outside them.

1. **Scope, `spawn`/`await`, channels and timeouts on the existing runtime** —
   [#116](https://github.com/cargopete/tato/issues/116), with the parser/checker/explain work and
   the interpreter slice. `src/tots` gains cancellation, bounded channels and scope join.
2. **Tots on the same scope and lowering** — [#10](https://github.com/cargopete/tato/issues/10) and
   [#58](https://github.com/cargopete/tato/issues/58). The scoped-tot acceptance criteria are
   tested against the same `scope` rules.
3. **Record and replay with task ids and virtual time** — [#91](https://github.com/cargopete/tato/issues/91);
   the journal schema and mismatch diagnostics include the task id field defined here.
4. **Runtime hardening** — [#27](https://github.com/cargopete/tato/issues/27): bounded mailboxes,
   supervision, deterministic single-worker mode, Miri/loom coverage.
5. **`par` and SIMD** — [#28](https://github.com/cargopete/tato/issues/28), using the purity rule
   and input-order guarantee above.
6. **Arena as a scope** — [#30](https://github.com/cargopete/tato/issues/30), built on the same
   scope block as #58 suggests.
7. **Durable and remote tots** — [#7](https://github.com/cargopete/tato/issues/7), if needed, can
   reuse the deterministic journal and stable task ids rather than inventing a second event log.

## Open questions

- Should `chan.send` on a closed channel return `Result` or be a runtime error? The first slice can
  make it a runtime error consistent with `todo()`/index errors and add `try_send` if needed.
- Should `select` be part of #116 or a follow-up? It is left out here; if added, ties must be broken
  by declaration order to preserve the replay rule.
- Whether `--record` should eventually support a parallel recording mode with a completion-order
  log. Not required now; the deterministic single-worker rule is the contract this design depends
  on.
- Exact diagnostic codes and wording for the new compile errors remain for #116, following the
  existing E03xx/E06xx scheme and `tato explain` pages.
