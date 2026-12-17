# tato: direction and roadmap to v0.x

Date: 2026-12-15. Repo: github.com/cargopete/tato. Live status is in the pinned tracker, issue #15.

## Pitch

**tato: the language agents write and read.** Its agents are tots. The compiler is the reviewer: it proves what a tot can do before it runs, and answers every mistake with a fix an agent can apply in one shot. Inspired by Lauren Tan's (@poteto) ideas, and independent of her work.

Who it is for: the engineer who has to answer for what an agent can do, and the developer whose agents write the code and who reviews shapes rather than bodies.

## How it is ordered

- Build order: five-minute install and hello-tot, grammar and agent-friendly diagnostics, tato-bench, Cranelift JIT and the tots runtime, arena and verify, Wasm, durability, self-hosting. The five-minute path (stage 1) runs on the existing interpreter and does not wait for any backend work.

- Agents are tots (#10), model calls are `think` (#6), and the flagship demo is tots fixing tato code (#13), because it uses the compiler's own diagnostics as the feedback loop and needs no external tools.

- Every hardware and AI target has its own issue with how it is measured, the current number where one can be measured today, and the target. Where nothing exists, the issue says "not measurable" rather than guessing.

- MCP and evals come after the bench. They matter, but grammar, diagnostics and the bench come first.

## Numbers measured today

- Front end today (release build, Apple M5 Pro, one thread, in-process, warm, 500 iterations of `check_source`): parse + check runs at 0.87M lines/s on `examples/raft/raft.tato` (996 lines, 1.15 ms) and 1.07M lines/s on `examples/nuthatch/indexer.tato` (605 lines). There is no codegen, so a full-compile number does not exist yet.

- `tato run` end-to-end (median of 50, release): 2.0 ms on `examples/shop.tato` (process spawn alone is 1.5 ms), 6.8 ms on the Nuthatch indexer, 142 ms on `raft.tato`.

- Fix-it coverage: Compile-time diagnostic codes carry safe or suggested fixes; runtime-only errors have no source repair. See `tests/fixits.rs` and `tests/fixeval/`.

- Not measured, because nothing exists to measure: tokens per task, first-try success, one-pass fix rate, tot spawn, edit-to-run, SIMD, Wasm, durability.

## Ranked roadmap

| # | Stage | Item | Size | Labels | Issue |
|---|---|---|---|---|---|
| 1 | 1 | CI: fmt, clippy, test and benchmarks on every push and PR | S | enhancement, good first issue | [#2](https://github.com/cargopete/tato/issues/2) |
| 2 | 1 | Typed tools: `tool` items, JSON Schema from types, `tato schema` and `tato call` | M | enhancement | [#1](https://github.com/cargopete/tato/issues/1) |
| 3 | 1 | User-declared effects as capabilities | M | enhancement | [#4](https://github.com/cargopete/tato/issues/4) |
| 4 | 1 | Text interpolation and record update | M | enhancement | [#5](https://github.com/cargopete/tato/issues/5) |
| 5 | 1 | `think`: model calls as a typed effect | L | enhancement | [#6](https://github.com/cargopete/tato/issues/6) |
| 6 | 1 | Tots: first-class spawnable agents | L | enhancement | [#10](https://github.com/cargopete/tato/issues/10) |
| 7 | 1 | `tato new hello-tot` project scaffold | S | enhancement, good first issue | [#11](https://github.com/cargopete/tato/issues/11) |
| 8 | 1 | Install: checksummed release binaries and `cargo install` | M | enhancement, help wanted | [#12](https://github.com/cargopete/tato/issues/12) |
| 9 | 1 | Flagship demo: tots write and fix tato code | M | documentation, enhancement | [#13](https://github.com/cargopete/tato/issues/13) |
| 10 | 1 | README and docs: quickstart around hello-tot | S | documentation | [#14](https://github.com/cargopete/tato/issues/14) |
| 11 | 2 | Formal grammar and a constrained-decoding spec | M | enhancement, help wanted | [#18](https://github.com/cargopete/tato/issues/18) |
| 12 | 2 | Diagnostics written for agents: a fix-it on every repairable error | M | enhancement | [#19](https://github.com/cargopete/tato/issues/19) |
| 13 | 2 | Lessons encoded in structure: user-defined lints and guards | M | enhancement | [#20](https://github.com/cargopete/tato/issues/20) |
| 14 | 3 | tato-bench v0: tato vs Python, TypeScript and Rust | L | enhancement, help wanted | [#21](https://github.com/cargopete/tato/issues/21) |
| 15 | 3 | Token-lean syntax, measured | M | enhancement | [#22](https://github.com/cargopete/tato/issues/22) |
| 16 | 3 | `eval` blocks and `tato eval` | M | enhancement | [#8](https://github.com/cargopete/tato/issues/8) |
| 17 | 3 | `tato mcp serve`: expose a file's tools over MCP stdio | M | enhancement | [#3](https://github.com/cargopete/tato/issues/3) |
| 18 | 3 | MCP-native: any MCP server is a typed module import | L | enhancement, help wanted | [#9](https://github.com/cargopete/tato/issues/9) |
| 19 | 4 | Compile-speed benchmark in CI | M | enhancement, help wanted | [#23](https://github.com/cargopete/tato/issues/23) |
| 20 | 4 | Content-addressed code: functions stored by hash | M | enhancement | [#24](https://github.com/cargopete/tato/issues/24) |
| 21 | 4 | Cranelift JIT backend, first slice | L | enhancement, help wanted | [#25](https://github.com/cargopete/tato/issues/25) |
| 22 | 4 | Hot reload: under 50 ms from edit to run | M | enhancement | [#26](https://github.com/cargopete/tato/issues/26) |
| 23 | 4 | Tots runtime: green threads, work stealing, a million tots | L | enhancement, help wanted | [#27](https://github.com/cargopete/tato/issues/27) |
| 24 | 4 | `par` and SIMD: every core, every lane | L | enhancement | [#28](https://github.com/cargopete/tato/issues/28) |
| 25 | 5 | `verify` blocks: a tot's output counts only once it is proven to work | M | enhancement | [#29](https://github.com/cargopete/tato/issues/29) |
| 26 | 5 | `arena N { ... } keep best by verify`: swarms as syntax | L | enhancement | [#30](https://github.com/cargopete/tato/issues/30) |
| 27 | 5 | Statecharts: hierarchical machines checked for deadlock | M | enhancement | [#31](https://github.com/cargopete/tato/issues/31) |
| 28 | 5 | Budgets as types: tokens, cost, latency and context window | L | enhancement | [#32](https://github.com/cargopete/tato/issues/32) |
| 29 | 5 | Speculative execution of model calls | M | enhancement | [#33](https://github.com/cargopete/tato/issues/33) |
| 30 | 6 | Wasm components: each tot sandboxed with only the capabilities its type names | L | enhancement, help wanted | [#34](https://github.com/cargopete/tato/issues/34) |
| 31 | 7 | Durable tots: journal, replay, checkpoint, resume and migrate | L | enhancement | [#7](https://github.com/cargopete/tato/issues/7) |
| 32 | 8 | Self-hosting demo: tots write and fix tato's own compiler | L | enhancement | [#35](https://github.com/cargopete/tato/issues/35) |

Tracker: #15 "Roadmap to v0.x" (pinned). Typed tools: PR #16.

## Stage 1: Five-minute path: install, hello-tot, flagship demo

Everything someone needs to install tato, write a tot, and watch tots fix tato code. It runs on the existing tree-walking interpreter; nothing here waits for a new backend.

### 1. CI: fmt, clippy, test and benchmarks on every push and PR (S, #2)

**Scope.**

A GitHub Actions workflow on push and pull_request that runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` on Linux and macOS. It is the precondition for every "measured in CI" target below: later items add their benchmark jobs to this workflow.

**Acceptance.**

- [ ] `.github/workflows/ci.yml` exists and is green on main once the rustfmt commit in PR #16 lands
- [ ] A README badge shows the status
- [ ] A `bench` job slot exists that later benchmark issues fill

### 2. Typed tools: `tool` items, JSON Schema from types, `tato schema` and `tato call` (M, #1)

**Scope.**

In review as PR #16. A `tool` is an `fn` exported across a JSON boundary: the compiler derives JSON Schema from its types, the runtime decodes JSON with path-precise errors, runs the tool with contracts on, and encodes the result. This is the base for MCP-native typed tool calls.

**Acceptance.**

- [ ] `tool` parses and checks like `fn`; an undocumented tool is E0701, a non-round-trippable type E0702, bad input E0703 with a JSON path
- [ ] `tato schema f.tato` prints MCP-shaped descriptors, and `tato call f.tato <tool> '<json>'` decodes, runs and prints JSON

### 3. User-declared effects as capabilities (M, #4)

**Scope.**

`effect orders` declares a capability. Tools, model calls and MCP imports carry effects, and rules and `tato view` treat user effects exactly as they treat `io`/`net`/`time`. This is what makes `uses {model, orders}` in the README's tot example real, and it is the type-level half of the Wasm capability sandbox later.

**Acceptance.**

- [ ] E0302 and E0602 accept declared effects, and declaring the same effect twice is E0207
- [ ] E0301's fix and E0601's call chain work for user effects
- [ ] A golden test covers one transitive rule violation through a tool, and the explain pages are updated

### 4. Text interpolation and record update (M, #5)

**Scope.**

Prompts are text built from values, and tot state is records updated one field at a time. Add `"Order {o.id} is {o.state}"` with checked expressions inside, and `{ r with field: e }`.

**Acceptance.**

- [ ] Both forms parse and type-check, and an interpolated expression may only use effects allowed at that site
- [ ] `examples/nuthatch` sheds its `with_*` helpers with its tests still green

### 5. `think`: model calls as a typed effect (L, #6)

**Scope.**

`think "..."` (and `ask` for a human) sends text to a model and decodes the reply into the expected type, using #1's schema of that type as structured output. A failed decode or `ensures` is fed back for a bounded number of retries. `model` is an effect, so rules can forbid it. Providers: a deterministic `mock` that reads replies from a file, then one real provider. Keys come from the environment only. First slice (M): `mock` plus one provider, inside ordinary `fn`s.

**Acceptance.**

- [ ] `think` type-checks against the expected type, and a non-decodable type is a compile error
- [ ] Decode failure after retries is a runtime diagnostic with the raw reply attached
- [ ] All tests use `mock`; no test needs a key or the network

### 6. Tots: first-class spawnable agents (L, #10)

**Scope.**

`tot name(args) -> T uses {...} { ... }` declares an agent. `spawn` starts one and returns a handle, `await` gets its typed result, and a tot may only reach the effects its signature names, checked transitively like any function. Handoffs are typed messages, and a tot may bind a `machine` as its protocol so `never` properties cover the swarm. First slice (M): `tot`, `spawn` and `await` on the existing interpreter, sequential under the hood; the fast runtime is a later issue.

**Acceptance.**

- [ ] The README's tot example parses and checks once #4 and #6 are in
- [ ] Calling an effect outside the tot's `uses` set is a compile error with the call chain
- [ ] Two cooperating tots in an example run deterministically against the `mock` provider

### 7. `tato new hello-tot` project scaffold (S, #11)

**Scope.**

`tato new <name>` creates `<name>/` with `tato.toml`, `main.tato` (one tot, one tool, one test, a `mock` replies file so it runs without a key), `.gitignore` and a README stub.

**Acceptance.**

- [ ] `tato new hello-tot && cd hello-tot && tato run main.tato` works offline
- [ ] `tato test main.tato` passes
- [ ] The command refuses to overwrite an existing directory, and a CLI test covers both

### 8. Install: checksummed release binaries and `cargo install` (M, #12)

**Scope.**

A release workflow on tags builds macOS (arm64, x86_64) and Linux (x86_64, aarch64) binaries and uploads each one with its `.sha256`. `install.sh` verifies the checksum before installing, and the README documents `cargo install --git https://github.com/cargopete/tato`. The crates.io name `tato` belongs to an unrelated crate, so the cargo route installs from git, and nothing is published to a registry as part of this issue.

**Acceptance.**

- [ ] A dry-run tag on a fork produces all four artefacts, each with its `.sha256`
- [ ] `install.sh` fails closed on a checksum mismatch, with a test
- [ ] Nothing is published to crates.io or npm

**Measurement.**

- **How:** Time from a clean machine to `tato run` printing hello-tot output, following only the README.
- **Current:** In CI, from nothing installed to `tato test` passing: under 2 s on clean macOS, Debian and Alpine machines with the binary served locally, and under 10 s with `cargo install` over the network in a `rust:slim` container. Not measured over the real download yet, because nothing has been released.
- **Target:** Under five minutes, including the download.

No number is claimed until it is measured in the repo.

### 9. Flagship demo: tots write and fix tato code (M, #13)

**Scope.**

The pitch-hook demo. `examples/tots-fix-tato/`: a `fixer` tot is handed a broken `.tato` file, calls the checker as a typed tool, applies machine-applicable fixes, asks a model for the rest, and loops until `tato check` is clean, with compiler errors as the whole feedback loop. A committed `mock` transcript makes it run offline; a real model makes it live.

**Acceptance.**

- [ ] Runs offline from the committed transcript in under a minute, with no key
- [ ] Converges on `examples/raft/broken_demo.tato` and `examples/nuthatch/broken_demo.tato`
- [ ] Prints the number of check/fix iterations it took, and the README walk-through is under 40 lines

**Measurement.**

- **How:** Iterations to a clean check and wall time, per broken file, offline and live.
- **Current:** Not measurable until #6 and #10 land. Today `tato fix` alone repairs 1 of the 6 errors in the Raft broken demo, because only the E0301 fix is safe.
- **Target:** Converges on both broken demos; the iteration count is published, not promised.

No number is claimed until it is measured in the repo.

### 10. README and docs: quickstart around hello-tot (S, #14)

**Scope.**

Replace the README's prediction framing with a hero that says what tato is, and credit the ideas that inspired it. Then a quickstart that starts at install and `tato new hello-tot`, with the Raft and Nuthatch showcases moved below it. A tot example in the hero is marked as target syntax until it parses.

**Acceptance.**

- [ ] The quickstart works top to bottom on a clean machine
- [ ] Every feature described exists; anything planned is labelled planned with its issue number

## Stage 2: Grammar and agent-friendly diagnostics

Make syntax errors from models impossible and every diagnostic one-shot fixable by an agent.

### 11. Formal grammar and a constrained-decoding spec (M, #18)

**Scope.**

Write tato's grammar as an EBNF reference plus a GBNF file usable for constrained decoding (llama.cpp style), and a JSON-schema-style token constraint where providers support it. The hand-written parser stays; a conformance test keeps the two in step. There is no inline assembly in the grammar and never will be: SIMD comes from `par` and vector primitives.

**Acceptance.**

- [ ] `docs/grammar/tato.ebnf` and `docs/grammar/tato.gbnf` exist
- [ ] A test accepts every example and golden file with both the parser and the grammar, and rejects every syntax-error fixture with both
- [ ] A fuzz test generates programs from the grammar and checks the parser accepts them

**Measurement.**

- **How:** Syntax-error rate of model output with and without the GBNF constraint, over the tato-bench task suite.
- **Current:** No grammar exists. The unconstrained syntax-error rate of models writing tato has not been measured.
- **Target:** 0% syntax errors under constrained decoding (by construction), with the parser/grammar conformance test green.

No number is claimed until it is measured in the repo.

### 12. Diagnostics written for agents: a fix-it on every repairable error (M, #19)

**Scope.**

Every diagnostic that has a mechanical repair carries a machine-applicable fix with an applicability level, and the message is written to be acted on by a model reading only the NDJSON. Add a fix-eval: a corpus of broken programs, an agent given only `tato check --json`, one attempt each.

**Acceptance.**

- [ ] Every code is either given a fix or documented in its explain page as having no mechanical repair, with the reason
- [ ] `tests/fixeval/` holds at least 50 broken programs with expected clean results
- [ ] `tato fix` round-trip guarantee still holds for every `safe` fix

**Measurement.**

- **How:** (a) Share of diagnostic codes that carry a fix. (b) One-pass fix rate: share of fix-eval programs a model makes clean in one attempt from the NDJSON alone.
- **Current:** (a) Compile-time codes carry safe or suggested fixes, with coverage checked by `tests/fixits.rs` against `tests/fixeval/`. Runtime-only errors are excluded. (b) Not measured.
- **Target:** (b) over 95% one-pass fix rate on the fix-eval.

No number is claimed until it is measured in the repo.

### 13. Lessons encoded in structure: user-defined lints and guards (M, #20)

**Scope.**

A repeated agent mistake becomes a compiler check, not a prose rule in a prompt. Extend `rule` beyond `forbid effect`: `forbid call X in "glob"`, `require call Y before X`, and lints over types, each with a stable code, a message and an optional fix. A project's `rules.tato` is the place lessons accumulate.

**Acceptance.**

- [ ] At least three new rule forms, each with a golden test and an explain page
- [ ] A rule violation reports the path that breaks it, like E0601 does today
- [ ] The README shows one lesson turned into a rule

## Stage 3: tato-bench v0 and MCP-native

The headline number, and typed MCP in both directions. Recommendation: start the bench harness in parallel with stage 2, so the grammar and fix-it work is measured against a baseline rather than asserted.

### 14. tato-bench v0: tato vs Python, TypeScript and Rust (L, #21)

**Scope.**

The headline number. The same task suite, solved by frontier models in tato, Python, TypeScript and Rust, with the same prompts and tool access. Each run records tokens in and out, first-try success (tests pass on the first attempt), fix iterations to green, runtime and cost. The runner, the tasks, the per-language test harnesses and the raw results live in the repo, and anyone with keys can reproduce them. Running it costs API money, so each full run needs Pete's go.

**Acceptance.**

- [ ] At least 30 tasks in v0, each with a hidden test suite per language
- [ ] At least two frontier models from different providers
- [ ] Results committed as JSON with model ids and dates, and a summary table generated from them
- [ ] The runner also supports `mock` so CI can check the harness without keys

**Measurement.**

- **How:** Per language and model: median tokens per solved task, first-try success rate, mean fix iterations, runtime of the solution, cost per solved task.
- **Current:** Not measured. Nothing exists yet.
- **Target:** tato wins on tokens and on first-try success against all three. The numbers are published whether or not it does.

No number is claimed until it is measured in the repo.

### 15. Token-lean syntax, measured (M, #22)

**Scope.**

Use the bench to make tato cheap for models to read and write: count tokens for equivalent programs under the main tokenizers, find the syntax that costs the most, and change it only where the change does not cost clarity or error rate.

**Acceptance.**

- [ ] A script reports tokens per program for tato and the Python/TS/Rust solutions of each bench task
- [ ] Every syntax change made for tokens cites the before and after numbers

**Measurement.**

- **How:** Tokens per equivalent program, per tokenizer, over the bench tasks.
- **Current:** Not measured.
- **Target:** Fewer tokens than Python, TypeScript and Rust per solved task (the bench headline).

No number is claimed until it is measured in the repo.

### 16. `eval` blocks and `tato eval` (M, #8)

**Scope.**

`eval "triage accuracy" { cases: [...], run: classify, score: exact_label, pass: 90 }`. The scorer must be pure (enforced), cases are checked against the run function's input type, and `--replay` makes it deterministic. This is the in-language form of what tato-bench measures from outside.

**Acceptance.**

- [ ] `tato eval f.tato [--json]` prints per-case scores and an aggregate and exits 1 below threshold
- [ ] An effectful scorer is a compile error
- [ ] An example eval runs offline in CI

### 17. `tato mcp serve`: expose a file's tools over MCP stdio (M, #3)

**Scope.**

`tato mcp serve f.tato` speaks MCP over stdio: `initialize`, `tools/list` from #1's descriptors, and `tools/call` via #1's decode, run and encode path. `Err` maps to `isError: true`, and record results are also returned as `structuredContent`.

**Acceptance.**

- [ ] An integration test drives the server over pipes through initialize, list and call
- [ ] A contract failure comes back as a tool error, not a crash
- [ ] The README shows how to register the server with an MCP client

### 18. MCP-native: any MCP server is a typed module import (L, #9)

**Scope.**

`use mcp "github" = "npx @modelcontextprotocol/server-github"` (or `tato mcp import`) runs `tools/list` and turns each tool into a typed `extern tool` with an `mcp_github` effect, its types generated from `inputSchema`/`outputSchema`. Calls go over stdio and results decode into the declared types.

**Acceptance.**

- [ ] Works against a fixture MCP server in the test suite (#3's server will do)
- [ ] Schemas tato cannot represent are reported, never silently widened
- [ ] A result that fails to decode is a typed `Err`

## Stage 4: Cranelift JIT and the tots runtime

The hardware targets. The Rust front end stays; this adds an IR and a Cranelift backend, with the interpreter kept as the reference semantics that the JIT is differentially tested against.

### 19. Compile-speed benchmark in CI (M, #23)

**Scope.**

A benchmark that measures lines per second for parse + check now, and for parse + check + codegen once the Cranelift backend exists, on the examples and on a generated 100k-line corpus. It runs in the CI bench job and fails on a regression of more than 10% against the stored baseline. This lands before the backend work so every backend change is measured.

**Acceptance.**

- [ ] `benches/compile.rs` (or `tato bench compile`) prints lines/s per phase
- [ ] A deterministic generator produces the 100k-line corpus
- [ ] CI stores the result per commit and flags regressions

**Measurement.**

- **How:** Lines per second, single thread, release build, per phase, on the examples and the 100k-line corpus. Hardware is printed with every result.
- **Current:** Front end today (release build, Apple M5 Pro, one thread, in-process, warm, 500 iterations of `check_source`): parse + check runs at 0.87M lines/s on `examples/raft/raft.tato` (996 lines, 1.15 ms) and 1.07M lines/s on `examples/nuthatch/indexer.tato` (605 lines). There is no codegen, so a full-compile number does not exist yet.
- **Target:** Over 1M lines/s for a full compile (parse, check, codegen) on a laptop.

No number is claimed until it is measured in the repo.

### 20. Content-addressed code: functions stored by hash (M, #24)

**Scope.**

Each item gets a hash over its normalised AST (names resolved, docs and whitespace excluded) plus the hashes of what it depends on. Check results, and later compiled code, are cached by that hash: compiled once, reused across files, tots and machines, and two tots editing different functions never conflict. First slice: `tato hash f.tato` and a check cache keyed by hash.

**Acceptance.**

- [ ] Hashes are stable under whitespace, doc and item-order changes, and change when behaviour changes, with tests for both
- [ ] Re-checking after a one-function edit only re-checks that function and its dependents
- [ ] The cache format is documented and versioned

**Measurement.**

- **How:** Incremental re-check time after editing one function in raft.tato and in the 100k-line corpus, against a full check.
- **Current:** No cache exists; every check is a full check (1.15 ms for raft.tato in-process).
- **Target:** Re-check cost proportional to the edit, not the file: under 10% of a full check on the 100k-line corpus.

No number is claimed until it is measured in the repo.

### 21. Cranelift JIT backend, first slice (L, #25)

**Scope.**

Today tato has a Rust front end and a tree-walking interpreter, and no IR or codegen. This adds a typed IR lowered from the checked AST and a Cranelift JIT behind it. It is a new backend, not a rewrite of the front end, and the interpreter stays as the reference semantics. First slice: pure functions over `Int` and `Bool` (no heap), with everything else falling back to the interpreter. LLVM for release builds is a later, optional backend and out of scope here.

**Acceptance.**

- [ ] `tato run --jit` runs pure Int/Bool functions natively and falls back cleanly for the rest
- [ ] A differential test runs every example and golden program under both engines and requires identical output and diagnostics
- [ ] Integer overflow is still a runtime error under the JIT

**Measurement.**

- **How:** Runtime of CPU-bound functions under the interpreter and the JIT; compile time per function.
- **Current:** Interpreter only. `tato run examples/raft/raft.tato` takes 142 ms end-to-end (median of 50), almost all of it interpretation of the simulation.
- **Target:** Set from the first slice's measurement; compile time must keep the full-compile target above 1M lines/s.

No number is claimed until it is measured in the repo.

### 22. Hot reload: under 50 ms from edit to run (M, #26)

**Scope.**

`tato run --watch f.tato` re-checks and re-runs on save, using the hash cache to re-check and re-compile only what changed, with the JIT as the dev loop.

**Acceptance.**

- [ ] Watch mode re-runs on save and prints diagnostics in the same format as `check`
- [ ] A benchmark script writes 100 one-function edits and timestamps the first output after each

**Measurement.**

- **How:** p50 and p95 from file write to first output, over 100 scripted edits to raft.tato.
- **Current:** No watch mode exists. A cold `tato run` end-to-end is 2.0 ms on shop.tato (of which 1.5 ms is process spawn) and 142 ms on raft.tato.
- **Target:** p95 under 50 ms.

No number is claimed until it is measured in the repo.

### 23. Tots runtime: green threads, work stealing, a million tots (L, #27)

**Scope.**

Replace #10's sequential tots with a real runtime: work-stealing green threads across all cores, zero-copy message passing between tots, and an arena allocator per tot freed in one go when it ends.

**Acceptance.**

- [ ] A microbenchmark spawns 1M tots that each receive one message and reply
- [ ] Results report ns per spawn, peak RSS and wall time, with the hardware
- [ ] Tot results stay deterministic under `mock` regardless of scheduling

**Measurement.**

- **How:** Median spawn latency, peak RSS at 1M live tots, and message round-trip latency.
- **Current:** Not measurable: there is no runtime.
- **Target:** Spawn under 1 µs, and over 1M concurrent tots on one machine.

No number is claimed until it is measured in the repo.

### 24. `par` and SIMD: every core, every lane (L, #28)

**Scope.**

A `par` construct fans data-parallel work across cores, and data-parallel primitives (`map`, `fold`, `zip` over lists of numbers) lower to SIMD through Cranelift on AVX-512 and NEON. GPU offload through a compute backend is a stretch goal and a separate follow-up.

**Acceptance.**

- [ ] `par map` checks that the body is pure and runs it across cores
- [ ] A test inspects the generated code and confirms vector instructions on x86-64 and aarch64

**Measurement.**

- **How:** Speed-up of `par map` over sequential on 10M Ints, by core count, and scalar vs vector throughput.
- **Current:** Not measurable: no `par`, no codegen.
- **Target:** Vector instructions emitted on both architectures; the speed-up target is set from the first measurement.

No number is claimed until it is measured in the repo.

## Stage 5: Arena, verify and the rest of the AI targets

### 25. `verify` blocks: a tot's output counts only once it is proven to work (M, #29)

**Scope.**

`verify { ... }` attaches property tests and invariants to a tot's result. The result is not returned until they pass, and a failure is fed back to the tot as a typed error. Builds on `ensures`, `test` and `eval`.

**Acceptance.**

- [ ] Property tests generate inputs from types
- [ ] A failing verify is fed back with the counterexample and retried within a bound
- [ ] `arena` can use verify as its ranking

**Measurement.**

- **How:** First-try success on tato-bench with and without `verify`.
- **Current:** Not measured.
- **Target:** A measurable increase; the number is reported, not assumed.

No number is claimed until it is measured in the repo.

### 26. `arena N { ... } keep best by verify`: swarms as syntax (L, #30)

**Scope.**

Fan out N tots across N models or providers on the same task and keep the winner by a typed ranking, usually `verify`. Losers are cancelled as soon as a winner is certain.

**Acceptance.**

- [ ] `arena` type-checks the body once and runs it N times with different providers
- [ ] Cancelled tots release their budget
- [ ] An example runs offline against `mock` providers

**Measurement.**

- **How:** Wall time of `arena 8` against a single tot, and bench success rate with and without arena.
- **Current:** Not measurable.
- **Target:** Wall time close to the slowest needed tot, not the sum; the success gain is reported.

No number is claimed until it is measured in the repo.

### 27. Statecharts: hierarchical machines checked for deadlock (M, #31)

**Scope.**

Extend `machine` (which already proves `never A ~> B`, unreachable states and stuck states by BFS) into statecharts: nested and parallel states, guards, and a deadlock check across parallel regions. A tot's protocol is a statechart.

**Acceptance.**

- [ ] Nested and parallel states parse and check
- [ ] Deadlocks across parallel regions are reported with a trace
- [ ] Existing machine diagnostics E0501-E0506 keep their meaning

**Measurement.**

- **How:** Check time on generated statecharts of 1k and 10k states.
- **Current:** Flat machines only; not benchmarked.
- **Target:** Set from the first measurement; checking stays interactive (well under a second) at 10k states.

No number is claimed until it is measured in the repo.

### 28. Budgets as types: tokens, cost, latency and context window (L, #32)

**Scope.**

A tot declares budgets (`budget {tokens: 20k, usd: 0.05, latency: 2s}`) and context windows are types (`Context<128k>`). The checker rejects a program whose static upper bound exceeds its budget where the bound is computable, and the runtime enforces the rest.

**Acceptance.**

- [ ] Over-budget programs are rejected with the path that exceeds the budget
- [ ] Runtime enforcement stops a tot at its budget with a typed error
- [ ] `arena` and `think` respect budgets

**Measurement.**

- **How:** Share of budget overruns caught statically versus at runtime in the test suite; enforcement overhead per model call.
- **Current:** Not measurable.
- **Target:** Zero unenforced overruns.

No number is claimed until it is measured in the repo.

### 29. Speculative execution of model calls (M, #33)

**Scope.**

Start likely model calls before their inputs are certain, and cancel the losers. Only pure prompts or ones whose effects are journalled are eligible, which the effect system can decide.

**Acceptance.**

- [ ] Speculation is only applied to calls the checker proves safe to discard
- [ ] Cancelled calls are accounted against the budget

**Measurement.**

- **How:** Latency saved and extra tokens spent on a bench scenario with fixed `mock` provider latencies.
- **Current:** Not measurable.
- **Target:** Lower end-to-end latency at a reported token overhead.

No number is claimed until it is measured in the repo.

## Stage 6: Wasm sandbox

### 30. Wasm components: each tot sandboxed with only the capabilities its type names (L, #34)

**Scope.**

Compile tots to Wasm components where each declared effect (tools, files, network) is a host import, so a tot physically cannot reach what its type does not name. First slice: the Cranelift pure subset compiled to a core Wasm module with `wasm-encoder`, run under wasmtime in tests.

**Acceptance.**

- [ ] A tot without `uses {net}` produces a module with no network import, verified by a test
- [ ] The pure subset runs identically under the interpreter, the JIT and Wasm

**Measurement.**

- **How:** Per-tot instantiation time and memory under wasmtime.
- **Current:** No Wasm target exists.
- **Target:** Set from the first measurement, with the 1 µs native spawn target as the reference.

No number is claimed until it is measured in the repo.

## Stage 7: Durability

### 31. Durable tots: journal, replay, checkpoint, resume and migrate (L, #7)

**Scope.**

Every effect already crosses one host boundary, so the runtime can journal each result. `--journal` records, `--replay` serves results from the journal and fails on divergence, `--resume` continues after a crash, and a tot can be checkpointed and resumed on another machine.

**Acceptance.**

- [ ] Replaying a recorded run gives identical output with no network
- [ ] A divergence names the first mismatched call
- [ ] Killing a run at random effect boundaries and resuming gives identical output
- [ ] The journal format is documented and versioned

**Measurement.**

- **How:** 100 runs killed at random effect boundaries and resumed: share with identical output. Checkpoint size and time.
- **Current:** Not measurable: no journal.
- **Target:** 100% identical output after resume.

No number is claimed until it is measured in the repo.

## Stage 8: Self-hosting demo

### 32. Self-hosting demo: tots write and fix tato's own compiler (L, #35)

**Scope.**

The launch demo. Tots take open issues on this repo, write the change, and use the compiler and test suite as their only feedback. Longer term, parts of the front end move into tato itself so the language is maintained in its own terms.

**Acceptance.**

- [ ] A documented run in which tots land at least one real compiler change through normal review and CI
- [ ] The transcript and the merged PR are linked from the README

**Measurement.**

- **How:** Number of compiler PRs authored by tots that pass review and CI, and iterations per PR.
- **Current:** Zero.
- **Target:** At least one merged, in public.

No number is claimed until it is measured in the repo.

## Implementation stack: what exists, what is new, cheapest first slice

1. **Rust compiler with a Cranelift backend.** Exists: a Rust front end (lexer, recursive-descent
   parser, checker) and a tree-walking interpreter. There is no IR and no codegen. Cranelift is a new
   backend plus an IR, not a rewrite: the front end stays and the interpreter becomes the reference the
   JIT is tested against. Cheapest slice: JIT pure Int/Bool functions and fall back for the rest. The
   compile-speed benchmark lands first, so the backend is measured from day one. LLVM for release
   builds stays optional and later.
2. **Wasm as a target.** Nothing exists. Cheapest slice: the same pure subset emitted as a core Wasm
   module with `wasm-encoder` and run under wasmtime in tests; components and capability imports follow.
3. **Content-addressed code.** Nothing exists. Cheapest slice: `tato hash` (per-item hashes over the
   normalised AST plus dependency hashes) and a check cache keyed by them.
4. **Strict types with fix-its for LLMs.** The strongest existing base: no `any`, no `null`, no implicit
   conversions, 35 stable codes with explain pages, NDJSON output and `tato fix`. Compile-time codes carry safe or suggested fixes,
   with a fix-eval corpus in `tests/fixeval/` and coverage tests in `tests/fixits.rs`. Runtime-only
   errors have no source repair.
5. **No raw asm.** True today and kept: the grammar has no `asm` form, and SIMD comes only from `par`
   and vector primitives.

## What was cut or de-emphasised

- The prediction framing ("our pre-launch guess", "grade our guesses") is out of the README and the repo description. tato is inspired by those ideas and stands on its own.
- "There is no LLM or agent primitive in the language" and the "no LLM primitives" non-goal are gone; tots and `think` are the point now.
- A triage swarm is no longer the flagship example. It can come back as an `arena` + MCP example once those exist.
