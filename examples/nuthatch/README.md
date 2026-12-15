# nuthatch-mini: an on-chain indexer and alert engine in Tater

A small, single-file model of a Nuthatch-style indexer: it replays a batch of decoded
chain events (USDC-style ERC-20 transfers, Polymarket-style order events, odds ticks, a
reorg), keeps balances, order states and market odds, and raises alerts. The point is to
show what Tater's checker can guarantee about such a program, not to index a real chain.
There is no network access: `net.post` in Tater v0.1 is a stub that prints what it would send.

```sh
cargo build --release
./target/release/tater check examples/nuthatch/indexer.tater
./target/release/tater view  examples/nuthatch/indexer.tater            # the shape, no bodies
./target/release/tater view  examples/nuthatch/indexer.tater --mermaid  # both machines
./target/release/tater test  examples/nuthatch/indexer.tater            # 7 tests
./target/release/tater run   examples/nuthatch/indexer.tater            # replays 18 events
./target/release/tater check --json examples/nuthatch/broken_demo.tater # 4 errors, on purpose
```

## What is in `indexer.tater`

| Piece | Tater feature | What it guarantees |
|---|---|---|
| `Event` (7 variants), `Alert` (5 variants), `Side` | sum types + exhaustive `match` | adding an event variant breaks every handler that forgot it (E0204) |
| `machine OrderState` Open / PartiallyFilled / Filled / Cancelled | machine + `never` | `never Cancelled ~> Filled`, `never Filled ~> Open`, `never Filled ~> Cancelled`, `never Cancelled ~> PartiallyFilled` are proven over the transition graph at check time; illegal steps are an `Err` at runtime |
| `machine Indexer` Syncing / Live / Reorging / Halted | machine + `never` | `never Halted ~> Live`, `never Halted ~> Reorging`; a reorg while still syncing halts the indexer |
| `apply_transfer` | `requires` / `ensures` | amount > 0, input has no negative row; result conserves total supply and has no negative row (overdraft is an `Err`, never a negative balance) |
| `apply_fill` | `requires` / `ensures` | 0 < qty <= remaining; `filled <= size` afterwards; state change goes through the machine |
| `process`, `process_all` | `ensures` | every event, valid or not, leaves total supply unchanged and never drops an alert |
| `detect_whale`, `detect_big_fill`, `detect_odds_move` | pure fns + rules | whale >= 1,000,000 USDC, fill notional >= 25,000 USDC, odds move >= 1000 bps |
| `emit_alert` (`uses {io}`), `post_webhook` (`uses {net}`), `dispatch_alerts`, `main` | effects | only the boundary may print or post |
| six `rule`s | `forbid effect` | no `net`/`io` in `apply_*`, no `io`/`net` in `detect_*`, no `net` in `process*`, no `io` in `render_*` (checked transitively) |

The replay core (`process_*`) validates input first and turns bad events into
`Rejected(...)` alerts, so handler contracts guard programmer errors, not chain data.
`tests/nuthatch.rs` proves the contracts still fire when a handler is called directly
with bad arguments (E0403).

Simplifications (honest list): the reorg only walks the `Indexer` machine and rewinds the
block number; it does not roll back already-applied events. Markets, balances and orders
are association lists searched by recursion (Tater v0.1 has no maps or loops). Amounts are
whole USDC, not 6-decimal integers.

## `broken_demo.tater`

Kept broken on purpose (do not fix it in place). It contains:

1. `apply_transfer` calls `emit` (which `uses {io}`) without declaring `io`, under the rule
   "handlers never print": **E0601** (rule, no fix) and **E0301** (missing effect).
2. `notify` posts a webhook but declares only `uses {io}`: **E0301** with a `safe` fix.
3. `describe` misses the `OrderCancelled` arm: **E0204** with a `suggested` fix.

`tater fix` on a copy applies exactly one edit (adds `net` to `notify`). The other three
need a human: the rule violation has no safe fix (the right change is deleting the
`emit` call), and the E0301 on `apply_transfer` is only `suggested` because declaring `io`
would just trade it for E0601 (this downgrade was added to Tater in Phase 2). The missing
arm's fix inserts `todo()`, which compiles but is not a real handler. The JSON snapshot
is `tests/golden/nuthatch_broken_demo.json`.
