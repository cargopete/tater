# Tater

**The language agents write and read.**

Tater is a typed language for agents, and its agents are **tots**. The compiler is the reviewer: it
proves what a tot can do (which tools, which effects, which state transitions) before it runs, and it
answers every mistake with a stable code and a machine-applicable fix, so an agent can repair its own
code in one pass and a human reviews the *shape* of a program with `tater view` instead of its bodies.

```tater
/// Route a ticket to a lane. This tot may call a model and read orders, and nothing else.
tot triage(t: Ticket) -> Lane uses {model, orders} {
  think "Which lane does this ticket belong in? {t.body}"
}
```

That snippet is the target syntax: `tot`, `think` and user-declared effects are on the
[roadmap](https://github.com/cargopete/tater/issues/15) and do not parse yet. What runs today is the
core underneath them: a static checker (types, effects, contracts, state machines, project rules) and a
tree-walking interpreter, in one Rust crate whose only dependencies are `serde` and `serde_json`.

Inspired by the ideas of [Lauren Tan (@poteto)](https://x.com/poteto), in particular that the language
you choose is a form of agent harness. Tater is an independent project, not affiliated with her or her
work. It was renamed in December 2026; see the [CHANGELOG](CHANGELOG.md).

## Showcase: Raft in Tater (`examples/raft/`)

The core of the [Raft consensus algorithm](https://raft.github.io/raft.pdf), rewritten in Tater so the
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
- **`broken_demo.tater`**: five classic Raft bugs (forgetting `votedFor` on restart, overwriting committed
  entries, a wall clock in the core, an undeclared effect, an unhandled `InstallSnapshot`). `tater check --json`
  catches all of them; `tater fix` repairs only the one that is safe to repair mechanically.

```sh
cargo build --release
./target/release/tater test  examples/raft/raft.tater               # test result: ok. 10 passed; 0 failed
./target/release/tater run   examples/raft/raft.tater               # 48 messages delivered, 11 lost to partitions
./target/release/tater view  examples/raft/raft.tater --mermaid     # 3 machines, 6 rules, 68 contracts
./target/release/tater check --json examples/raft/broken_demo.tater # 6 errors, on purpose
```

```
$ tater check examples/raft/broken_demo.tater
error[E0505] never-violated: `never Granted ~> Open` is violated by the path Granted --restart--> Open
  --> broken_demo.tater:15:3
```

See [examples/raft/README.md](examples/raft/README.md) for the scenario trace, the Mermaid diagrams and
an honest list of simplifications.

## Showcase: `examples/nuthatch/`

A mini Nuthatch-style on-chain indexer and Polymarket order-lifecycle alert engine written
in Tater: event sum types with exhaustive `match`, an order `machine` and an indexer
`machine` with `never` safety invariants, pure handlers with `requires`/`ensures`
(supply conservation, no negative balances, fills never exceed size), effectful
`uses {io}`/`uses {net}` boundary functions, and `rule`s that forbid effects in handlers.
`broken_demo.tater` breaks those rules on purpose so you can watch `tater check --json`
catch it and `tater fix` repair the safe part. See [examples/nuthatch/README.md](examples/nuthatch/README.md).

```sh
cargo build --release
./target/release/tater run  examples/nuthatch/indexer.tater
./target/release/tater check --json examples/nuthatch/broken_demo.tater
```

## Quickstart

```sh
cargo build --release
./target/release/tater check examples/shop.tater        # ok: shop.tater checks clean
./target/release/tater test  examples/shop.tater        # runs every `test` block
./target/release/tater run   examples/shop.tater        # runs `main`, contracts on
./target/release/tater view  examples/shop.tater --mermaid
./target/release/tater check tests/golden/shop.tater --json   # NDJSON diagnostics
./target/release/tater fix   tests/golden/shop.tater --dry-run
./target/release/tater explain E0301
cargo test                                            # the whole suite
```

| Command | Does |
|---|---|
| `tater check <file> [--json]` | Parse, type-check, effect-check, verify machines and rules |
| `tater run <file>` | Check, then run `main` with contracts enabled |
| `tater test <file> [--json]` | Check, then run every `test` block |
| `tater view <file> [--mermaid]` | Human view: docs, signatures + effects + contracts, rules, machines. No bodies |
| `tater explain <code>` | Long-form explanation and example fix for a code |
| `tater fix <file> [--dry-run]` | Apply all `safe` fixes in place, repeating until none are left (`--dry-run` prints a diff) |

Exit codes: `0` ok, `1` diagnostics / failed tests / runtime contract failure, `2` usage.

## Language tour

```tater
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

(The `//` comments above are for this README only; Tater itself rejects `//` with E0104.)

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

**Effects** are `io`, `net`, `time`. A function's effects (its host calls plus its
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
`examples/events.tater`, which replays a list of events through the `Order` machine.

**Machines** generate a sum type (states are its variants, `Order.Draft` or bare
`Draft` in patterns) and one function per event. The checker rejects unreachable
states (E0501), stuck non-final states (E0502), transitions out of final states (E0503),
duplicate `(state, event)` pairs (E0504), violated `never A ~> B` properties with the
offending path printed (E0505), and unknown states (E0506).

**Rules** `rule "name": forbid effect E in "glob"` fail the build (E0601) when any function
whose name matches the glob (`*`, `?`) has effect E directly or transitively; the
message prints the call chain, e.g. `via \`lookup\` -> \`fetch_rate\` -> \`net.post\``.

## Diagnostics

`--json` writes NDJSON: one diagnostic per line in deterministic order (by byte offset,
then code), then a summary line. Lines/cols are 1-based, `byte` is 0-based, `end` is
exclusive. Each diagnostic has a stable `code`, a `slug`, notes, and fixes with
`applicability` `safe` (apply without review; `tater fix` does) or `suggested` (review first).

```json
{"code":"E0301","severity":"error","slug":"effect-not-declared","message":"fn `checkout` calls `charge`, which uses `net`, but `checkout` declares no effects","file":"shop.tater","span":{...},"notes":[...],"fixes":[{"title":"declare the effect on `checkout`","applicability":"safe","edits":[{"span":{...},"insert":" uses {net}"}]}],"explain":"tater explain E0301"}
{"summary":{"errors":1,"warnings":0,"ok":false}}
```

**Fix round-trip guarantee:** for every diagnostic with a `safe` fix, applying the fix and
re-checking removes that diagnostic, and `tater fix` reaches a clean file. `cargo test`
enforces this over every golden case (`tests/golden/*.tater`, snapshots in `*.json`;
regenerate with `UPDATE_GOLDEN=1 cargo test`).

Codes never change meaning. Ranges: `E01xx` syntax, `E02xx` types, `E03xx` effects,
`E04xx` contracts (static and runtime), `E05xx` machines, `E06xx` rules. Every code has an
explain page, embedded in the binary (`tater explain <code>`) and mirrored in
`docs/explain/<code>.md`; a test fails if any emitted code lacks one.

## Non-goals for v0.1

No user generics, traits, closures or higher-order functions; no mutation or loops; no
modules or imports; no JS/WASM backend; no SMT or static contract proving; no formatter,
LSP or concurrency; no FFI beyond the host bindings.

## Layout

```
src/lexer.rs   tokens + spans          src/check.rs    types, effects, contracts, machines, rules
src/parser.rs  recursive descent       src/interp.rs   interpreter + runtime contracts
src/ast.rs     AST                     src/view.rs     human view / Mermaid
src/diag.rs    diagnostics, NDJSON     src/explain.rs  code table + explain texts
src/lib.rs     check/fix/test API      src/main.rs     CLI
examples/      shop.tater (spec example + main), events.tater (lists + machine replay)
               raft/ (Raft consensus core + partition simulation, broken_demo fixture)
               nuthatch/ (indexer + order-lifecycle alert showcase, broken_demo fixture; see docs/history/PHASE2.md)
tests/         lang.rs, cli.rs, nuthatch.rs, raft.rs, brand.rs, golden/, runtime/
```
