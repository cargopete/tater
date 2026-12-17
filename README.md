# tato

**The language agents write and read.**

[Official website](https://tatolang.dev)

tato is a typed language for agents, and its agents are **tots**. The compiler is the reviewer: before
anything runs it works out which effects a function can reach and which states a tot can end up in, and
holds the code to what its signatures and machines say. Every mistake gets a stable code, and `tato fix`
applies the repairs that need no review. A human reads the *shape* of a program (types, effects,
contracts, machines, rules) with `tato view` instead of reading bodies.

```tato
/// Route a ticket to a lane. This tot may call a model and read orders, and nothing else.
tot triage(t: Ticket) -> Lane uses {model, orders} {
  think "Which lane does this ticket belong in? {t.body}"
}
```

That is where it is going. User-declared effects [work today](#calling-out-extern-fn); `tot` and `think` are
on the [roadmap](docs/roadmap.md) and do not parse yet, so the example above is target syntax. What runs today is the core underneath them: a static checker and a tree-walking
interpreter, in one Rust crate (deps: `serde`, `serde_json`).

Inspired by the ideas of Lauren Tan, in particular that the language you
choose is a form of agent harness. tato is an independent project, with no affiliation.

## Quickstart

macOS or Linux, on arm64 or x86_64:

```sh
curl -fsSL https://raw.githubusercontent.com/cargopete/tato/main/install.sh | sh
export PATH="$HOME/.local/bin:$PATH"
tato new hello-tot
cd hello-tot
tato run main.tato     # hello, world. I am a tot.
tato test main.tato    # test result: ok. 3 passed; 0 failed
```

The installer downloads one binary, checks it against the SHA-256 published beside it, and installs
nothing if they differ. `TATO_VERSION` picks a release and `TATO_INSTALL_DIR` a directory. With a Rust
toolchain you can build it instead:

```sh
cargo install --locked --git https://github.com/cargopete/tato tato
```

Not `cargo install tato`: that name on crates.io belongs to an unrelated crate.

Now break it. Delete ` uses {io}` from `greet` in `main.tato`. The function still prints, but its
signature no longer says so, and the compiler will not have it:

```
$ tato check main.tato
error[E0301] effect-not-declared: fn `greet` calls `io.print`, which uses `io`, but `greet` declares no effects
  --> main.tato:25:3
   |
25 |   io.print(think_reply(name));
   |   ^^^^^^^^^^^^^^^^^^^^^^^^^^^
   = fix (safe): declare the effect on `greet`
   = see: tato explain E0301

1 error(s) in main.tato

$ tato fix main.tato
main.tato:25:3 E0301 (safe): declare the effect on `greet`
applied 1 safe edit(s) to main.tato
```

## Showcase: Raft in tato (`examples/raft/`)

The core of the [Raft consensus algorithm](https://raft.github.io/raft.pdf), rewritten in tato so the
compiler reviews the parts that make consensus hard:

- **Machines with `never` invariants, proven at check time**: `Role` (Follower / Candidate / Leader /
  Removed), `Ballot` with `never Granted ~> Open` (no double voting in a term) and `EntryState` with
  `never Committed ~> Truncated` (committed entries are never rewritten).
- **All five safety properties from the paper's Figure 3 as runtime contracts**: Election Safety, Log
  Matching, Leader Completeness and State Machine Safety re-checked across every pair of servers after
  every simulated message, plus Leader Append-Only per handler. Also term monotonicity, one vote per term,
  and the Figure 8 commit rule.
- **Effect isolation**: six `rule`s keep the consensus core (`raft_*`) and the simulator (`sim_*`) free of
  `io`, `net` and `time`, checked transitively. Only `main` prints.
- **A deterministic partition scenario**: two stale leaders, a truncated uncommitted write, the election
  restriction refusing a stale candidate, log backtracking, Figure 8. All three servers converge on one log.
- **`broken_demo.tato`**: five classic Raft bugs (forgetting `votedFor` on restart, overwriting committed
  entries, a wall clock in the core, an undeclared effect, an unhandled `InstallSnapshot`). `tato check --json`
  catches all of them; `tato fix` repairs only the one that is safe to repair mechanically.

```sh
cargo build --release
./target/release/tato test  examples/raft/raft.tato               # test result: ok. 10 passed; 0 failed
./target/release/tato run   examples/raft/raft.tato               # 48 messages delivered, 11 lost to partitions
./target/release/tato view  examples/raft/raft.tato --mermaid     # 3 machines, 6 rules, 68 contracts
./target/release/tato check --json examples/raft/broken_demo.tato # 6 errors, on purpose
```

```
$ tato check examples/raft/broken_demo.tato
error[E0505] never-violated: `never Granted ~> Open` is violated by the path Granted --restart--> Open
  --> broken_demo.tato:15:3
```

See [examples/raft/README.md](examples/raft/README.md) for the scenario trace, the Mermaid diagrams and
an honest list of simplifications.

## Demos: `examples/demos/`

![A tot repairs eight faults planted in the Raft core, guided by what tato prints](examples/demos/fix-loop/demo.gif)

A model repairs eight faults planted in the Raft core, with nothing to go on but what tato prints. Its
replies are a recording of a live run; every check happens on your machine. The others: eight tots compete
under a verify step, 458 sabotaged builds of Raft meet the compiler, three bugs hide in a million lines,
and a million tots are alive at once. Each is one script that runs offline, and
[examples/demos/README.md](examples/demos/README.md) says what is real in it and what is staged.

## Showcase: `examples/nuthatch/`

A mini Nuthatch-style on-chain indexer and Polymarket order-lifecycle alert engine written
in tato: event sum types with exhaustive `match`, an order `machine` and an indexer
`machine` with `never` safety invariants, pure handlers with `requires`/`ensures`
(supply conservation, no negative balances, fills never exceed size), effectful
`uses {io}`/`uses {net}` boundary functions, and `rule`s that forbid effects in handlers.
`broken_demo.tato` breaks those rules on purpose so you can watch `tato check --json`
catch it and `tato fix` repair the safe part. See [examples/nuthatch/README.md](examples/nuthatch/README.md).

```sh
cargo build --release
./target/release/tato run  examples/nuthatch/indexer.tato
./target/release/tato check --json examples/nuthatch/broken_demo.tato
```

## Commands

From a checkout:

```sh
cargo build --release
./target/release/tato check examples/shop.tato        # ok: shop.tato checks clean
./target/release/tato test  examples/shop.tato        # runs every `test` block
./target/release/tato run   examples/shop.tato        # runs `main`, contracts on
./target/release/tato view  examples/shop.tato --mermaid
./target/release/tato check tests/golden/shop.tato --json   # NDJSON diagnostics
./target/release/tato fix   tests/golden/shop.tato --dry-run
./target/release/tato explain E0301
cargo test --all-features                             # the whole suite, with the JIT's
```

| Command | Does |
|---|---|
| `tato new <name>` | Start a project: a small tot that runs, with tests and two things to break |
| `tato check <file> [--json]` | Parse, type-check, effect-check, verify machines and rules |
| `tato run <file> [--jit]` | Check, then run `main` with contracts enabled |
| `tato test <file> [--json] [--jit]` | Check, then run every `test` block |
| `tato jit <file>` | Which functions `--jit` compiles to native code, and why the rest stay interpreted |
| `tato view <file> [--mermaid]` | Human view: docs, signatures + effects + contracts, rules, machines. No bodies |
| `tato explain <code>` | Long-form explanation and example fix for a code |
| `tato fix <file> [--suggested] [--dry-run] [--json]` | Apply all `safe` fixes in place, repeating until none are left. `--suggested` takes the best guess for the rest too, `--dry-run` prints a diff, `--json` says what was applied and what is left |
| `tato grammar <format>` | The grammar as `ebnf`, `gbnf`, `lark` or `structural-tag`, for constrained decoding |
| `tato schema <file>` | JSON Schema descriptors for every `tool`, in the MCP `tools/list` shape |
| `tato call <file> <tool> [json]` | Decode a JSON object of arguments, run the tool with contracts on, print the JSON result |
| `tato eval <file> [--json] [--replay <journal>]` | Score the file's `eval` items over their cases; exit 1 below `pass` |
| `tato mcp serve <file> [--host <command>]` | Serve the file's tools to an MCP client over stdin and stdout |

Exit codes: `0` ok, `1` diagnostics / failed tests / runtime contract failure, `2` usage.

`--jit` is a spike, and only there if you build with `--features jit`. It compiles functions over
`Int`, `Bool` and payload-free enums, and interprets the rest; output and diagnostics are the same
either way. [docs/jit-and-tots.md](docs/jit-and-tots.md) says what it covers, what it costs and what
is missing, and the same for the runtime for tots that is being built next to it.

## Language tour

```tato
type Money = { cents: Int }                 // records
type Event = Pay | Ship | Cancel            // sum types (variants may carry values: Circle(Int))

machine Order {                             // finite state machine = sum type + event fns
  states Draft, Paid, Shipped, Cancelled
  initial Draft
  final Shipped, Cancelled
  on pay: Draft -> Paid
  on ship: Paid -> Shipped
  on cancel: Draft -> Cancelled
  on cancel: Paid -> Cancelled
  never Cancelled ~> Shipped                // path property, checked by BFS
}

rule "pricing stays pure": forbid effect net in "price_*"   // project rule, transitive

/// Total price for a line item.            // the only comment form: `///` above an item
fn price_total(unit: Money, qty: Int) -> Money
  requires qty > 0                          // contracts: Bool, effect-free, checked at runtime
  ensures result.cents >= unit.cents        // `result` is the return value
{ Money { cents: unit.cents * qty } }

fn charge(amount: Money) -> Result<Unit, Text> uses {net} {   // effects in the signature
  net.post("https://pay.example/charge", amount.cents)
}

fn checkout(order: Order, unit: Money, qty: Int) -> Result<Order, Text> uses {net} {
  charge(price_total(unit, qty))?;          // `?` propagates Err
  Order.pay(order)                          // generated: Order.pay(s: Order) -> Result<Order, Text>
}

test "paid orders ship, cancelled orders do not" {
  let paid = Order.pay(Order.Draft)?;       // in tests, an Err from `?` fails the test
  assert(Order.ship(paid) == Ok(Order.Shipped));
  assert(is_err(Order.ship(Order.Cancelled)))
}
```

(The `//` comments above are for this README only; tato itself rejects `//` with E0104.)

**Types.** `Int` (i64, overflow is a runtime error), `Bool`, `Text`, `Unit`, records,
sum types, machines, and built-in `Option<T>`, `Result<T, E>`, `List<T>`. No `any`, no
`null`, no user generics, no implicit conversions. Signatures are fully annotated;
`let` types are inferred (optionally annotated). `None`, `Ok(x)`, `Err(e)` and `[]`
leave one side of their type open until it meets a known type (a deliberate v0.1
simplification of full inference).

**Expressions.** `let x = e;`, `if c { } else { }`, `match e { A => .., B(x) => .., _ => .. }`,
blocks ending in an expression, `+ - * /` on Int, `+` on Text, comparisons, `&& || !`,
record literals `Money { cents: 1 }`, field access, list literals `[a, b]`, `?`.
No loops and no mutation: recursion only. In `if`/`match` heads, `Name {` is not a
record literal unless parenthesised.

**Match** must be exhaustive over sum types, machines, `Option` and `Result`; matches on
other types need `_`. A missing arm is E0204 with a `suggested` fix that inserts the
missing arms with `todo()` bodies.

**Effects** are `io`, `net`, `time`, and any the file declares with `effect <name>`. A function's effects (its host calls plus its
callees' declared effects) must be a subset of its `uses {...}`. A violation is E0301
with a `safe` fix that edits the signature (downgraded to `suggested` when a `forbid` rule bans that effect for the function, since declaring it would only trade E0301 for E0601).

**Built-ins and host bindings.**

| Name | Type | Effect |
|---|---|---|
| `assert(c)` | `Bool -> Unit` (fails with E0405) | |
| `is_err(r)`, `is_ok(r)` | `Result<_, _> -> Bool` | |
| `Ok(x)`, `Err(e)`, `Some(x)`, `None` | constructors | |
| `todo()` | never returns (runtime E0406) | |
| `io.print(v)` | any value `-> Unit` | `io` |
| `net.post(url, body)` | `(Text, any) -> Result<Unit, Text>`; **stub**: prints what it would post | `net` |
| `time.now()` | `-> Int` (Unix seconds) | `time` |
| `list.len(l)` | `List<T> -> Int` | |
| `list.get(l, i)` | `(List<T>, Int) -> Option<T>` | |
| `list.push(l, x)` | `(List<T>, T) -> List<T>` (returns a new list) | |
| `text.from_int(n)`, `text.len(t)` | `Int -> Text`, `Text -> Int` | |

Lists are processed by recursion over an index with `list.get`; see
`examples/events.tato`, which replays a list of events through the `Order` machine.

**Machines** generate a sum type (states are its variants, `Order.Draft` or bare
`Draft` in patterns) and one function per event. The checker rejects unreachable
states (E0501), stuck non-final states (E0502), transitions out of final states (E0503),
duplicate `(state, event)` pairs (E0504), violated `never A ~> B` properties with the
offending path printed (E0505), and unknown states (E0506).

**Tools** are functions declared with `tool` instead of `fn`. Inside tato they are ordinary
functions; they are also exported across a JSON boundary, with a schema derived from their types.

```tato
/// Look up an order by id. Read-only.
tool lookup_order(id: Int) -> Result<Order, Text> requires id > 0 { ... }
```

```sh
tato schema examples/tools/orders.tato                         # name, description, inputSchema, outputSchema
tato call examples/tools/orders.tato lookup_order '{"id": 1001}'
tato call examples/tools/orders.tato lookup_order '{"id": "1001"}'   # E0703 at `$.id`
```

The `///` doc is the tool's description and is required (E0701). Records become objects with
exactly their fields (an `Option` field may be omitted), machine states and payload-free variants
become strings, `V(x)` becomes `{"V": x}` and `V(x, y)` becomes `{"V": [x, y]}`. Types with no single
JSON form (`Option<Option<T>>`, `Option<Unit>`) are rejected in tool signatures (E0702). For a tool
returning `Result`, `tato call` prints the `Ok` value and exits 0, or prints the `Err` value and exits 1.
Pure tools are annotated `readOnlyHint`. See `examples/tools/orders.tato`.

### Calling out: `extern fn`

An `extern fn` has a signature and no body. A process you choose answers it, so it can be backed by
anything: a database, an API, a library in another language.

```tato
/// Reading orders from the outside world.
effect orders

type Order = { id: Int, customer: Text, cents: Int }

/// Fetch one order by id from the order system.
extern fn fetch_order(id: Int) -> Order uses {orders}
```

`orders` is an effect like the built-in three: a caller has to declare it (E0301), and
`forbid effect orders` rules see it transitively (E0601). The whole program is in
[`examples/extern/`](examples/extern/), with a host in Python's standard library:

```sh
tato run  examples/extern/orders.tato --host "python3 examples/extern/host.py"
# order 1001: ada owes 4200 cents
# order 1002: grace owes 1350 cents
tato test examples/extern/orders.tato      # no host: the test replaces the extern
```

`run`, `test`, `call` and `mcp serve` take `--host <command>`. tato starts the command once, through `sh -c`, at
the first call, and speaks one JSON object per line:

```
-> {"id":1,"fn":"fetch_order","args":{"id":1001}}       on the host's stdin
<- {"id":1,"ok":{"id":1001,"customer":"ada","cents":4200}}   on its stdout
<- {"id":1,"err":"no such order"}                            or this
```

Values are encoded as for tools, and an `ok` is checked against the declared return type before the
program sees it. No host is E0705, and an `err`, a crash or 30 seconds of silence is E0707. A reply of the
wrong type is asked for again (see below), and is E0708 when it never decodes. The host gets its own process group, which is killed with
it on a failure or when tato is done. All three stop the program with exit code 1; for a failure
the program should handle, return a `Result`. `tato check` never starts a host.

### Model calls, recorded replies and `tato eval`

A model call needs no construct of its own: it is an `extern fn` with an effect like `model`, answered by a host
that talks to a model. Two things make that work. Every request carries `"returns"`, the JSON Schema of the declared
return type, so a host can ask for structured output. And a reply that does not decode is asked for again, with
`"error"` (the decoder's message and JSON path) added to the same request, up to three attempts; then it is E0708,
which carries the last error and the raw reply. Every attempt is a line in the journal.

`--record <file>` (with `--host`) writes every request and reply to a journal, and `--replay <file>` answers from one
instead of a host: no process, no network, no key. A run that makes another call than the journal has is E0709. The
journal is `{"tato_journal":1}` and then one object per line, `{"seq":1,"fn":"classify","args":{...},"ok":<reply>}`
(`"err"` in place of `ok` for a host error, `"error"` on a retry).

`eval` scores a function over cases, by equality:

```tato
eval "triage accuracy" {
  run: classify,
  cases: [(Ticket { subject: "Charged twice", body: "..." }, Billing), ...],
  pass: 80,
}
```

`run` takes one parameter, the input of a case; `expected` has its return type. `tato eval <file> [--json]` prints a
line per case and the aggregate, and exits 1 when fewer than `pass` percent of the cases pass. It takes `--host`,
`--record` and `--replay` like `run`. [`examples/triage/`](examples/triage/) has ten cases, a journal, and a host
that reads its endpoint and key from the environment:

```sh
tato eval examples/triage/triage.tato --replay examples/triage/replies.ndjson   # offline, exit 0
```

A test swaps an extern for an ordinary function with the same parameter and return types:

```tato
fn fake_order(id: Int) -> Order { Order { id: id, customer: "test", cents: 100 } }

test "summary reads the order" using { fetch_order = fake_order } {
  assert(summary(7) == "order 7: test owes 100 cents")
}
```

Effects describe what tato code can reach. They do not sandbox the host, which is an ordinary process
with your permissions.

### Use the tools from an agent (MCP)

`tato mcp serve <file>` is an MCP server on stdin and stdout, with one tool per `tool` in the file.
Add it to your client's `mcpServers` config (use absolute paths, and the full path to `tato` if the
client does not share your `PATH`):

```json
{
  "mcpServers": {
    "orders": {
      "command": "tato",
      "args": ["mcp", "serve", "/path/to/tato/examples/tools/orders.tato"]
    }
  }
}
```

Bad arguments, a failed contract and a returned `Err` come back as a result with `isError: true`, so
the model can read the message and try again. What a tool prints goes to stderr. The file is checked
once, at start, and is not served if it has errors. The server speaks MCP 2025-11-25 and the earlier
revisions that open with `initialize`.

**Rules** `rule "name": forbid effect E in "glob"` fail the build (E0601) when any function
whose name matches the glob (`*`, `?`) has effect E directly or transitively; the
message prints the call chain, e.g. `via \`lookup\` -> \`fetch_rate\` -> \`net.post\``.

## Diagnostics

`--json` writes NDJSON: one diagnostic per line in deterministic order (by byte offset,
then code), then a summary line. Lines/cols are 1-based, `byte` is 0-based, `end` is
exclusive. Each diagnostic has a stable `code`, a `slug`, notes, and fixes with
`applicability` `safe` (apply without review; `tato fix` does) or `suggested` (review first).
An edit puts `insert` in place of `span`, and `delete` says what stands there now, if
anything. All the errors in a file come at once, syntax errors included.

```json
{"code":"E0301","severity":"error","slug":"effect-not-declared","message":"fn `checkout` calls `charge`, which uses `net`, but `checkout` declares no effects","file":"shop.tato","span":{...},"notes":[...],"fixes":[{"title":"declare the effect on `checkout`","applicability":"safe","edits":[{"span":{...},"insert":" uses {net}"}]}],"explain":"tato explain E0301"}
{"summary":{"errors":1,"warnings":0,"ok":false}}
```

**Every compile error carries a fix**, best first, as edits to apply together. The compiler
has tried it: errors are mended one at a time in a copy, the copy is checked again, and the
fix that leaves the fewest errors is the one offered. So the fixes also fit together, and
making the first one of every diagnostic at once is usually enough. Where a program cannot
be mended without knowing what it was for, the fix leaves a `todo()` hole. A violated
`never` or `rule` is the spec, so no fix touches it: it is the code that has to give. The
runtime codes (E0403 to E0407, E0703, E0705 to E0709) have no mechanical fix, and their pages say why.

**Fix round-trip guarantee:** applying a `safe` fix removes its diagnostic and adds no other.
The compiler checks that before it calls a fix `safe`, and `cargo test` checks it again on
every broken program in the repo and on hundreds of damaged ones. `tests/fixeval/` holds
the broken programs with what one pass makes of them, and `tests/golden/*.json` the exact
diagnostics; regenerate both with `UPDATE_GOLDEN=1 cargo test`.

With hundreds of errors in one file, or many megabytes of source, the compiler stops trying
after a fixed amount of work and offers the remaining fixes untried. `safe` is then not proven.

Codes never change meaning. Ranges: `E01xx` syntax, `E02xx` types, `E03xx` effects,
`E04xx` contracts (static and runtime), `E05xx` machines, `E06xx` rules, `E07xx` tools and hosts, `E08xx` evals. Every code has an
explain page, embedded in the binary (`tato explain <code>`) and mirrored in
`docs/explain/<code>.md`; a test fails if any emitted code lacks one.

## Grammar

[`docs/grammar/tato.ebnf`](docs/grammar/tato.ebnf) is the whole syntax, tokens included. From
it `tato grammar` derives what inference servers take, so that a model can only write
programs that parse: GBNF for llama.cpp and XGrammar, Lark for llguidance, and an XGrammar
structural tag for tato inside a Markdown answer. The parser is still written by hand; tests
hold the two to the same language, token by token. See
[docs/grammar/README.md](docs/grammar/README.md).

The grammar keeps a model to the syntax but does not teach it the language, so give it this
README as well:

```sh
tato grammar gbnf > tato.gbnf
llama-cli -m model.gguf --grammar-file tato.gbnf -sysf README.md -st -n 1000 -p "Write a ..."
```

## Non-goals for v0.1

No user generics, traits, closures or higher-order functions; no mutation or loops; no
modules or imports; no JS/WASM backend; no SMT or static contract proving; no formatter,
LSP or concurrency; no FFI beyond the host bindings and `extern fn`.

## Benchmarks

[tato-bench](bench/README.md) puts tato next to Python, TypeScript and Rust on what can be measured today.
On an Apple M5 Pro, [full results here](bench/results/2026-12-15-m5-pro.md):

| | tato | Python | TypeScript | Rust |
|---|---:|---:|---:|---:|
| Type-check the same program, 100k lines of tato | 75.3 ms | 325 ms (`ty`) | 218 ms (`tsc`) | 1,090 ms (`rustc`) |
| Source to first output, types checked | 1.66 ms | 29.8 ms | 116 ms | 52.4 ms |
| Model-written programs that compile first try | 78/80 | 79/80 | 80/80 | 80/80 |

The speed is the front end's: nothing here generates code, and tato's checker has less to do than the others.
Models get tato right about as often, with a one-page guide in the prompt, but spend 1.5 to 2.9 times the output
tokens on it, and most of the extra is reasoning rather than code ([#22](https://github.com/cargopete/tato/issues/22)).

## Layout

```
install.sh     checksummed installer   scripts/        release binaries, the quickstart on clean machines
src/scaffold.rs `tato new`, which writes examples/hello-tot/
src/lexer.rs   tokens + spans          src/check.rs    types, effects, contracts, machines, rules
src/parser.rs  recursive descent       src/interp.rs   interpreter + runtime contracts
src/ast.rs     AST                     src/view.rs     human view / Mermaid
src/diag.rs    diagnostics, NDJSON     src/explain.rs  code table + explain texts
src/repair.rs  fixes for syntax errors src/check/      fixits.rs: fixes for what the checker finds
src/recover.rs tries them, all errors  src/fix.rs      applies them
src/grammar.rs grammar exports         docs/grammar/   the grammar and its exports
src/lib.rs     check/fix/test API      src/main.rs     CLI
src/jit/       typed IR + Cranelift    src/tots/       actor runtime (not reachable from tato yet)
src/schema.rs  tool JSON Schema, JSON encode/decode
src/host.rs    the `--host` process behind `extern fn`, and the journal
src/eval.rs    `tato eval`
src/mcp.rs     `tato mcp serve`: the tools over MCP stdio
examples/      shop.tato (spec example + main), events.tato (lists + machine replay)
               tools/ (typed tools: `tato schema`, `tato call`)
               extern/ (a user effect and an `extern fn`, answered by a Python host)
               raft/ (Raft consensus core + partition simulation, broken_demo fixture)
               nuthatch/ (indexer + order-lifecycle alert showcase, broken_demo fixture; see PHASE2.md)
benches/       jit.rs, tots.rs: plain programs that print what they measured and on what machine
tests/         lang.rs, cli.rs, fixits.rs, grammar.rs, nuthatch.rs, raft.rs, tools.rs, mcp.rs, jit.rs, tots.rs,
               schema/, fixeval/ (broken programs, and each after one pass of fixes)
```
