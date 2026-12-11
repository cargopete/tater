# tato Phase 2: examples/nuthatch showcase

Date: 2026-12-11. Built with `cargo build --release`; `cargo clippy --all-targets` clean. All outputs below
were produced by `./target/release/tato` (shown as `tato`) from the repo root, copied verbatim.

## What was built

- `examples/nuthatch/indexer.tato` (one file): a mini Nuthatch-style indexer and Polymarket order-lifecycle
  alert engine. `Event` (7 variants) and `Alert` (5 variants) sum types with exhaustive matches; `machine OrderState`
  (Open -> PartiallyFilled -> Filled, Open/PartiallyFilled -> Cancelled, 4 `never` invariants) and `machine Indexer`
  (Syncing -> Live -> Reorging -> Live, any -> Halted, 2 `never` invariants); pure handlers with contracts
  (`apply_transfer` conserves supply and never goes negative, `apply_fill` requires qty <= remaining and ensures
  filled <= size, `process`/`process_all` ensure supply is conserved for every event); effectful boundary
  (`emit_alert` uses io, `post_webhook` uses net via the stub); six `forbid effect` rules over `apply_*`,
  `detect_*`, `process*`, `render_*`; an 18-event sample batch replayed by `main`; 7 `test` blocks.
- `examples/nuthatch/broken_demo.tato`: kept broken (E0601 + 2x E0301 + E0204).
- `examples/nuthatch/README.md`: the showcase explained, with an honest list of simplifications.
- `tests/nuthatch.rs` (6 tests): indexer checks / tests / runs through the library path the CLI uses and via the binary;
  contracts fire (E0403) when handlers are called directly with bad arguments; golden JSON for broken_demo
  (`tests/golden/nuthatch_broken_demo.json`); fix round trip on broken_demo; the new fix downgrade below.

## tato feature added: rule-aware E0301 fix

Before: E0301 (effect not declared) always carried a `safe` fix that adds the effect to `uses {...}`. When a
`forbid effect` rule bans that effect for the function, `tato fix` would happily apply it, trading E0301 for E0601
and making the code look more deliberate in its rule breaking. Now, if any rule forbids that effect for the function
name, the fix is `suggested` and a note says `declaring `io` would violate rule "..."; remove the call instead`.
Change: `src/check.rs` (`Checker.rules`, `check_effects`), explain text for E0301 (`src/explain.rs`,
`docs/explain/E0301.md`), README. Test: `effect_fix_downgraded_when_a_rule_forbids_it`. No existing golden changed.

No other language features were needed: `+` on Text, `text.from_int`, `list.get/push/len` and recursion were enough.

## Rough edges found while writing it

- The checker caught my own spec mistake: I first wrote `never Syncing ~> Reorging`, which is false (Syncing -> Live
  -> Reorging); E0505 printed the path. Replaced with `never Halted ~> Reorging`.
- No record update syntax: every state change rebuilds the whole record (`with_fill`, `with_parts`, ...).
- No generics or maps: three near-identical association-list helpers (balances, orders, markets).
- `//` comments are rejected, so section separators had to go; only `///` docs above items.
- `tato view --mermaid` prints the full view plus mermaid blocks, so it repeats the view output.
- Reorg handling is modelled only at the machine level (no rollback of applied events).

## `tato check examples/nuthatch/indexer.tato`

~~~~
$ tato check examples/nuthatch/indexer.tato
ok: indexer.tato checks clean (71 items)
[exit 0]
~~~~

## `tato view examples/nuthatch/indexer.tato`

~~~~
$ tato view examples/nuthatch/indexer.tato
/// Which side of a prediction-market order book an order sits on.
type Side = Buy | Sell

/// One decoded on-chain event. Amounts are whole USDC; prices are basis points of $1 (0..10000).
/// Transfer(from, to, amount), OrderPlaced(id, market, side, price_bps, size), OrderFilled(id, qty),
/// OrderCancelled(id), OddsUpdate(market, price_bps), ChainHead(block), Reorg(depth).
type Event = Transfer(Text, Text, Int) | OrderPlaced(Int, Text, Side, Int, Int) | OrderFilled(Int, Int) | OrderCancelled(Int) | OddsUpdate(Text, Int) | ChainHead(Int) | Reorg(Int)

/// Something a human (or a webhook consumer) should hear about.
/// WhaleTransfer(from, to, amount), BigFill(order_id, market, notional), OddsMove(market, old_bps, new_bps),
/// ReorgDetected(depth), Rejected(reason).
type Alert = WhaleTransfer(Text, Text, Int) | BigFill(Int, Text, Int) | OddsMove(Text, Int, Int) | ReorgDetected(Int) | Rejected(Text)

/// Lifecycle of a Polymarket-style limit order.
machine OrderState
  states  Open, PartiallyFilled, Filled, Cancelled
  initial Open
  final   Filled, Cancelled
  on fill_part: Open -> PartiallyFilled
  on fill_part: PartiallyFilled -> PartiallyFilled
  on fill_all: Open -> Filled
  on fill_all: PartiallyFilled -> Filled
  on cancel: Open -> Cancelled
  on cancel: PartiallyFilled -> Cancelled
  never Cancelled ~> Filled
  never Filled ~> Open
  never Filled ~> Cancelled
  never Cancelled ~> PartiallyFilled
  fn OrderState.fill_part(s: OrderState) -> Result<OrderState, Text>  [pure]
  fn OrderState.fill_all(s: OrderState) -> Result<OrderState, Text>  [pure]
  fn OrderState.cancel(s: OrderState) -> Result<OrderState, Text>  [pure]

/// Lifecycle of the indexer itself.
machine Indexer
  states  Syncing, Live, Reorging, Halted
  initial Syncing
  final   Halted
  on caught_up: Syncing -> Live
  on reorg: Live -> Reorging
  on resynced: Reorging -> Live
  on halt: Syncing -> Halted
  on halt: Live -> Halted
  on halt: Reorging -> Halted
  never Halted ~> Live
  never Halted ~> Reorging
  fn Indexer.caught_up(s: Indexer) -> Result<Indexer, Text>  [pure]
  fn Indexer.reorg(s: Indexer) -> Result<Indexer, Text>  [pure]
  fn Indexer.resynced(s: Indexer) -> Result<Indexer, Text>  [pure]
  fn Indexer.halt(s: Indexer) -> Result<Indexer, Text>  [pure]

/// An ERC-20 balance row.
type Balance = { holder: Text, amount: Int }

/// A resting or finished order.
type Order = { id: Int, market: Text, side: Side, price: Int, size: Int, filled: Int, state: OrderState }

/// Last seen odds for a market, in basis points.
type Market = { name: Text, price: Int }

/// Everything the indexer knows after replaying a prefix of the chain.
type World = { ledger: List<Balance>, orders: List<Order>, markets: List<Market>, alerts: List<Alert>, indexer: Indexer, block: Int }

rule "handlers never touch the network": forbid effect net in "apply_*"

rule "handlers never print": forbid effect io in "apply_*"

rule "detectors are pure": forbid effect io in "detect_*"

rule "detectors never post": forbid effect net in "detect_*"

rule "the replay core is pure": forbid effect net in "process*"

rule "rendering is pure": forbid effect io in "render_*"

/// A transfer at or above this many USDC is a whale transfer.
fn whale_threshold() -> Int  [pure]

/// A fill whose notional (qty * price / 10000) reaches this many USDC is a big fill.
fn big_fill_threshold() -> Int  [pure]

/// An odds move of at least this many basis points is worth an alert.
fn odds_move_threshold() -> Int  [pure]

fn abs(n: Int) -> Int  [pure]
  ensures result >= 0

/// Balance of `who`, 0 if never seen.
fn balance_of(bals: List<Balance>, who: Text, i: Int) -> Int  [pure]
  requires i >= 0

/// Sum of every balance from index `i`.
fn total_supply(bals: List<Balance>, i: Int) -> Int  [pure]
  requires i >= 0

/// True when no balance from index `i` is negative.
fn all_non_negative(bals: List<Balance>, i: Int) -> Bool  [pure]
  requires i >= 0

/// Copy `src` into `acc`, replacing (or finally appending) the row for `who`.
fn set_balance(src: List<Balance>, who: Text, amount: Int, i: Int, found: Bool, acc: List<Balance>) -> List<Balance>  [pure]
  requires amount >= 0
  requires i >= 0

/// Contract helper: an Ok ledger has the same supply as `before` and no negative row.
fn conserves(before: List<Balance>, after: Result<List<Balance>, Text>) -> Bool  [pure]

/// Apply one ERC-20 transfer. Overdrafts are an Err, never a negative balance.
fn apply_transfer(bals: List<Balance>, from: Text, to: Text, amount: Int) -> Result<List<Balance>, Text>  [pure]
  requires amount > 0
  requires all_non_negative(bals, 0)
  ensures conserves(bals, result)

fn remaining(o: Order) -> Int  [pure]

/// Contract helper: an Ok order never fills past its size.
fn within_size(r: Result<Order, Text>) -> Bool  [pure]

fn with_fill(o: Order, filled: Int, st: OrderState) -> Order  [pure]

/// Fill `qty` of an order, driving the OrderState machine.
fn apply_fill(o: Order, qty: Int) -> Result<Order, Text>  [pure]
  requires qty > 0
  requires qty <= remaining(o)
  ensures within_size(result)

/// Cancel an order. Filled or already-cancelled orders are an Err from the machine.
fn apply_cancel(o: Order) -> Result<Order, Text>  [pure]

fn find_order(orders: List<Order>, id: Int, i: Int) -> Option<Order>  [pure]
  requires i >= 0

fn replace_order(orders: List<Order>, o: Order, i: Int, acc: List<Order>) -> List<Order>  [pure]
  requires i >= 0
  ensures list.len(result) == list.len(acc) + list.len(orders) - i

/// Last known odds for `name`, or None.
fn price_of(ms: List<Market>, name: Text, i: Int) -> Option<Int>  [pure]
  requires i >= 0

fn set_price(ms: List<Market>, name: Text, price: Int, i: Int, found: Bool, acc: List<Market>) -> List<Market>  [pure]
  requires price >= 0 && price <= 10000
  requires i >= 0

fn detect_whale(from: Text, to: Text, amount: Int) -> Option<Alert>  [pure]

fn notional(qty: Int, price: Int) -> Int  [pure]
  requires qty >= 0
  requires price >= 0 && price <= 10000
  ensures result >= 0 && result <= qty

fn detect_big_fill(o: Order, qty: Int) -> Option<Alert>  [pure]

fn detect_odds_move(market: Text, old: Option<Int>, new: Int) -> Option<Alert>  [pure]

fn with_parts(w: World, ledger: List<Balance>, orders: List<Order>, markets: List<Market>) -> World  [pure]

fn with_indexer(w: World, ix: Indexer, block: Int) -> World  [pure]

fn add_alert(w: World, a: Alert) -> World  [pure]

fn add_opt(w: World, a: Option<Alert>) -> World  [pure]

fn process_transfer(w: World, from: Text, to: Text, amount: Int) -> World  [pure]

fn process_place(w: World, id: Int, market: Text, side: Side, price: Int, size: Int) -> World  [pure]

fn process_fill(w: World, id: Int, qty: Int) -> World  [pure]

fn process_cancel(w: World, id: Int) -> World  [pure]

fn process_odds(w: World, market: Text, price: Int) -> World  [pure]

/// A reorg walks the Indexer machine Live -> Reorging -> Live; any illegal step halts it.
fn process_reorg(w: World, depth: Int) -> World  [pure]

fn process_head(w: World, block: Int) -> World  [pure]

/// Replay one event. Every event either updates the world or becomes a Rejected alert.
fn process(w: World, e: Event) -> World  [pure]
  ensures total_supply(result.ledger, 0) == total_supply(w.ledger, 0)
  ensures list.len(result.alerts) >= list.len(w.alerts)

fn process_all(w: World, events: List<Event>, i: Int) -> World  [pure]
  requires i >= 0
  ensures total_supply(result.ledger, 0) == total_supply(w.ledger, 0)

fn render_side(s: Side) -> Text  [pure]

fn render_alert(a: Alert) -> Text  [pure]

fn render_order(o: Order) -> Text  [pure]

fn render_state(s: OrderState) -> Text  [pure]

/// Only market-moving alerts go to the webhook; rejections are local noise.
fn worth_posting(a: Alert) -> Bool  [pure]

fn emit_alert(a: Alert) -> Unit  [uses {io}]

/// Webhook delivery. `net.post` is a stub in tato v0.1: it prints instead of sending.
fn post_webhook(a: Alert) -> Result<Unit, Text>  [uses {net}]

fn dispatch_alerts(alerts: List<Alert>, i: Int) -> Result<Unit, Text>  [uses {io, net}]
  requires i >= 0

fn print_balances(bals: List<Balance>, i: Int) -> Unit  [uses {io}]
  requires i >= 0

fn print_orders(orders: List<Order>, i: Int) -> Unit  [uses {io}]
  requires i >= 0

fn genesis() -> World  [pure]

/// A realistic batch: USDC transfers (one whale, one overdraft), Polymarket-style orders
/// placed / partially filled / filled / cancelled (plus two bad fills), an odds jump and a reorg.
fn sample_batch() -> List<Event>  [pure]

fn main() -> Result<Unit, Text>  [uses {io, net}]

tests
  test "transfers conserve total supply"
  test "overdrafts are rejected and never go negative"
  test "fills drive the order machine"
  test "machine invariants hold at runtime"
  test "the replay core guards contracts instead of tripping them"
  test "alert detection thresholds"
  test "the sample batch ends where we expect"
[exit 0]
~~~~

## `tato view --mermaid examples/nuthatch/indexer.tato`

~~~~
$ tato view --mermaid examples/nuthatch/indexer.tato
/// Which side of a prediction-market order book an order sits on.
type Side = Buy | Sell

/// One decoded on-chain event. Amounts are whole USDC; prices are basis points of $1 (0..10000).
/// Transfer(from, to, amount), OrderPlaced(id, market, side, price_bps, size), OrderFilled(id, qty),
/// OrderCancelled(id), OddsUpdate(market, price_bps), ChainHead(block), Reorg(depth).
type Event = Transfer(Text, Text, Int) | OrderPlaced(Int, Text, Side, Int, Int) | OrderFilled(Int, Int) | OrderCancelled(Int) | OddsUpdate(Text, Int) | ChainHead(Int) | Reorg(Int)

/// Something a human (or a webhook consumer) should hear about.
/// WhaleTransfer(from, to, amount), BigFill(order_id, market, notional), OddsMove(market, old_bps, new_bps),
/// ReorgDetected(depth), Rejected(reason).
type Alert = WhaleTransfer(Text, Text, Int) | BigFill(Int, Text, Int) | OddsMove(Text, Int, Int) | ReorgDetected(Int) | Rejected(Text)

/// Lifecycle of a Polymarket-style limit order.
machine OrderState
  states  Open, PartiallyFilled, Filled, Cancelled
  initial Open
  final   Filled, Cancelled
  on fill_part: Open -> PartiallyFilled
  on fill_part: PartiallyFilled -> PartiallyFilled
  on fill_all: Open -> Filled
  on fill_all: PartiallyFilled -> Filled
  on cancel: Open -> Cancelled
  on cancel: PartiallyFilled -> Cancelled
  never Cancelled ~> Filled
  never Filled ~> Open
  never Filled ~> Cancelled
  never Cancelled ~> PartiallyFilled
  fn OrderState.fill_part(s: OrderState) -> Result<OrderState, Text>  [pure]
  fn OrderState.fill_all(s: OrderState) -> Result<OrderState, Text>  [pure]
  fn OrderState.cancel(s: OrderState) -> Result<OrderState, Text>  [pure]
```mermaid
stateDiagram-v2
  [*] --> Open
  Open --> PartiallyFilled: fill_part
  PartiallyFilled --> PartiallyFilled: fill_part
  Open --> Filled: fill_all
  PartiallyFilled --> Filled: fill_all
  Open --> Cancelled: cancel
  PartiallyFilled --> Cancelled: cancel
  Filled --> [*]
  Cancelled --> [*]
```

/// Lifecycle of the indexer itself.
machine Indexer
  states  Syncing, Live, Reorging, Halted
  initial Syncing
  final   Halted
  on caught_up: Syncing -> Live
  on reorg: Live -> Reorging
  on resynced: Reorging -> Live
  on halt: Syncing -> Halted
  on halt: Live -> Halted
  on halt: Reorging -> Halted
  never Halted ~> Live
  never Halted ~> Reorging
  fn Indexer.caught_up(s: Indexer) -> Result<Indexer, Text>  [pure]
  fn Indexer.reorg(s: Indexer) -> Result<Indexer, Text>  [pure]
  fn Indexer.resynced(s: Indexer) -> Result<Indexer, Text>  [pure]
  fn Indexer.halt(s: Indexer) -> Result<Indexer, Text>  [pure]
```mermaid
stateDiagram-v2
  [*] --> Syncing
  Syncing --> Live: caught_up
  Live --> Reorging: reorg
  Reorging --> Live: resynced
  Syncing --> Halted: halt
  Live --> Halted: halt
  Reorging --> Halted: halt
  Halted --> [*]
```

/// An ERC-20 balance row.
type Balance = { holder: Text, amount: Int }

/// A resting or finished order.
type Order = { id: Int, market: Text, side: Side, price: Int, size: Int, filled: Int, state: OrderState }

/// Last seen odds for a market, in basis points.
type Market = { name: Text, price: Int }

/// Everything the indexer knows after replaying a prefix of the chain.
type World = { ledger: List<Balance>, orders: List<Order>, markets: List<Market>, alerts: List<Alert>, indexer: Indexer, block: Int }

rule "handlers never touch the network": forbid effect net in "apply_*"

rule "handlers never print": forbid effect io in "apply_*"

rule "detectors are pure": forbid effect io in "detect_*"

rule "detectors never post": forbid effect net in "detect_*"

rule "the replay core is pure": forbid effect net in "process*"

rule "rendering is pure": forbid effect io in "render_*"

/// A transfer at or above this many USDC is a whale transfer.
fn whale_threshold() -> Int  [pure]

/// A fill whose notional (qty * price / 10000) reaches this many USDC is a big fill.
fn big_fill_threshold() -> Int  [pure]

/// An odds move of at least this many basis points is worth an alert.
fn odds_move_threshold() -> Int  [pure]

fn abs(n: Int) -> Int  [pure]
  ensures result >= 0

/// Balance of `who`, 0 if never seen.
fn balance_of(bals: List<Balance>, who: Text, i: Int) -> Int  [pure]
  requires i >= 0

/// Sum of every balance from index `i`.
fn total_supply(bals: List<Balance>, i: Int) -> Int  [pure]
  requires i >= 0

/// True when no balance from index `i` is negative.
fn all_non_negative(bals: List<Balance>, i: Int) -> Bool  [pure]
  requires i >= 0

/// Copy `src` into `acc`, replacing (or finally appending) the row for `who`.
fn set_balance(src: List<Balance>, who: Text, amount: Int, i: Int, found: Bool, acc: List<Balance>) -> List<Balance>  [pure]
  requires amount >= 0
  requires i >= 0

/// Contract helper: an Ok ledger has the same supply as `before` and no negative row.
fn conserves(before: List<Balance>, after: Result<List<Balance>, Text>) -> Bool  [pure]

/// Apply one ERC-20 transfer. Overdrafts are an Err, never a negative balance.
fn apply_transfer(bals: List<Balance>, from: Text, to: Text, amount: Int) -> Result<List<Balance>, Text>  [pure]
  requires amount > 0
  requires all_non_negative(bals, 0)
  ensures conserves(bals, result)

fn remaining(o: Order) -> Int  [pure]

/// Contract helper: an Ok order never fills past its size.
fn within_size(r: Result<Order, Text>) -> Bool  [pure]

fn with_fill(o: Order, filled: Int, st: OrderState) -> Order  [pure]

/// Fill `qty` of an order, driving the OrderState machine.
fn apply_fill(o: Order, qty: Int) -> Result<Order, Text>  [pure]
  requires qty > 0
  requires qty <= remaining(o)
  ensures within_size(result)

/// Cancel an order. Filled or already-cancelled orders are an Err from the machine.
fn apply_cancel(o: Order) -> Result<Order, Text>  [pure]

fn find_order(orders: List<Order>, id: Int, i: Int) -> Option<Order>  [pure]
  requires i >= 0

fn replace_order(orders: List<Order>, o: Order, i: Int, acc: List<Order>) -> List<Order>  [pure]
  requires i >= 0
  ensures list.len(result) == list.len(acc) + list.len(orders) - i

/// Last known odds for `name`, or None.
fn price_of(ms: List<Market>, name: Text, i: Int) -> Option<Int>  [pure]
  requires i >= 0

fn set_price(ms: List<Market>, name: Text, price: Int, i: Int, found: Bool, acc: List<Market>) -> List<Market>  [pure]
  requires price >= 0 && price <= 10000
  requires i >= 0

fn detect_whale(from: Text, to: Text, amount: Int) -> Option<Alert>  [pure]

fn notional(qty: Int, price: Int) -> Int  [pure]
  requires qty >= 0
  requires price >= 0 && price <= 10000
  ensures result >= 0 && result <= qty

fn detect_big_fill(o: Order, qty: Int) -> Option<Alert>  [pure]

fn detect_odds_move(market: Text, old: Option<Int>, new: Int) -> Option<Alert>  [pure]

fn with_parts(w: World, ledger: List<Balance>, orders: List<Order>, markets: List<Market>) -> World  [pure]

fn with_indexer(w: World, ix: Indexer, block: Int) -> World  [pure]

fn add_alert(w: World, a: Alert) -> World  [pure]

fn add_opt(w: World, a: Option<Alert>) -> World  [pure]

fn process_transfer(w: World, from: Text, to: Text, amount: Int) -> World  [pure]

fn process_place(w: World, id: Int, market: Text, side: Side, price: Int, size: Int) -> World  [pure]

fn process_fill(w: World, id: Int, qty: Int) -> World  [pure]

fn process_cancel(w: World, id: Int) -> World  [pure]

fn process_odds(w: World, market: Text, price: Int) -> World  [pure]

/// A reorg walks the Indexer machine Live -> Reorging -> Live; any illegal step halts it.
fn process_reorg(w: World, depth: Int) -> World  [pure]

fn process_head(w: World, block: Int) -> World  [pure]

/// Replay one event. Every event either updates the world or becomes a Rejected alert.
fn process(w: World, e: Event) -> World  [pure]
  ensures total_supply(result.ledger, 0) == total_supply(w.ledger, 0)
  ensures list.len(result.alerts) >= list.len(w.alerts)

fn process_all(w: World, events: List<Event>, i: Int) -> World  [pure]
  requires i >= 0
  ensures total_supply(result.ledger, 0) == total_supply(w.ledger, 0)

fn render_side(s: Side) -> Text  [pure]

fn render_alert(a: Alert) -> Text  [pure]

fn render_order(o: Order) -> Text  [pure]

fn render_state(s: OrderState) -> Text  [pure]

/// Only market-moving alerts go to the webhook; rejections are local noise.
fn worth_posting(a: Alert) -> Bool  [pure]

fn emit_alert(a: Alert) -> Unit  [uses {io}]

/// Webhook delivery. `net.post` is a stub in tato v0.1: it prints instead of sending.
fn post_webhook(a: Alert) -> Result<Unit, Text>  [uses {net}]

fn dispatch_alerts(alerts: List<Alert>, i: Int) -> Result<Unit, Text>  [uses {io, net}]
  requires i >= 0

fn print_balances(bals: List<Balance>, i: Int) -> Unit  [uses {io}]
  requires i >= 0

fn print_orders(orders: List<Order>, i: Int) -> Unit  [uses {io}]
  requires i >= 0

fn genesis() -> World  [pure]

/// A realistic batch: USDC transfers (one whale, one overdraft), Polymarket-style orders
/// placed / partially filled / filled / cancelled (plus two bad fills), an odds jump and a reorg.
fn sample_batch() -> List<Event>  [pure]

fn main() -> Result<Unit, Text>  [uses {io, net}]

tests
  test "transfers conserve total supply"
  test "overdrafts are rejected and never go negative"
  test "fills drive the order machine"
  test "machine invariants hold at runtime"
  test "the replay core guards contracts instead of tripping them"
  test "alert detection thresholds"
  test "the sample batch ends where we expect"
[exit 0]
~~~~

## `tato test examples/nuthatch/indexer.tato`

~~~~
$ tato test examples/nuthatch/indexer.tato
test "transfers conserve total supply" ... ok
test "overdrafts are rejected and never go negative" ... ok
test "fills drive the order machine" ... ok
test "machine invariants hold at runtime" ... ok
test "the replay core guards contracts instead of tripping them" ... ok
test "alert detection thresholds" ... ok
test "the sample batch ends where we expect" ... ok
test result: ok. 7 passed; 0 failed
[exit 0]
~~~~

## `tato run examples/nuthatch/indexer.tato`

~~~~
$ tato run examples/nuthatch/indexer.tato
nuthatch-mini: replayed 18 events, head block 21400003, indexer state:
Live
balances (USDC), supply 7950000:
  0xA11CE 4750000
  0xB0B 1050000
  0xCAFE 500000
  0xD00D 1150000
  0xWHALE 500000
orders:
  order 1 BUY ETH-5K-Q1 @4200 filled 100000/100000 Filled
  order 2 SELL FED-CUT-MAR @6100 filled 0/20000 Cancelled
  order 3 BUY FED-CUT-MAR @4700 filled 120000/300000 PartiallyFilled
alerts (9):
[alert] WHALE  1500000 USDC 0xCAFE -> 0xWHALE
[net.post stub] would POST "WHALE  1500000 USDC 0xCAFE -> 0xWHALE" to https://hooks.example/nuthatch/alerts
[alert] FILL   order 1 on ETH-5K-Q1 notional 25200 USDC
[net.post stub] would POST "FILL   order 1 on ETH-5K-Q1 notional 25200 USDC" to https://hooks.example/nuthatch/alerts
[alert] REJECT order 2: OrderState: no transition `fill_part` from `Cancelled`
[alert] ODDS   FED-CUT-MAR 6100 -> 4700 bps
[net.post stub] would POST "ODDS   FED-CUT-MAR 6100 -> 4700 bps" to https://hooks.example/nuthatch/alerts
[alert] REJECT transfer of 9999999 from 0xB0B exceeds balance 1050000
[alert] REORG  depth 2, indexer resynced
[alert] FILL   order 3 on FED-CUT-MAR notional 56400 USDC
[net.post stub] would POST "FILL   order 3 on FED-CUT-MAR notional 56400 USDC" to https://hooks.example/nuthatch/alerts
[alert] REJECT fill of 10 on order 1 exceeds remaining 0
[alert] WHALE  1000000 USDC 0xWHALE -> 0xD00D
[net.post stub] would POST "WHALE  1000000 USDC 0xWHALE -> 0xD00D" to https://hooks.example/nuthatch/alerts
=> Ok(())
[exit 0]
~~~~

## `tato check --json examples/nuthatch/broken_demo.tato`

~~~~
$ tato check --json examples/nuthatch/broken_demo.tato
{"code":"E0601","severity":"error","slug":"forbidden-effect","message":"fn `apply_transfer` has effect `io` (transitively, via `emit` -> `io.print`), but rule \"handlers never print\" forbids `io` in \"apply_*\"","file":"broken_demo.tato","span":{"start":{"line":15,"col":4,"byte":504},"end":{"line":15,"col":18,"byte":518}},"notes":[{"message":"rule \"handlers never print\" is declared here","span":{"start":{"line":4,"col":1,"byte":179},"end":{"line":4,"col":59,"byte":237}}}],"fixes":[],"explain":"tato explain E0601"}
{"code":"E0301","severity":"error","slug":"effect-not-declared","message":"fn `apply_transfer` calls `emit`, which uses `io`, but `apply_transfer` declares no effects","file":"broken_demo.tato","span":{"start":{"line":18,"col":3,"byte":579},"end":{"line":18,"col":41,"byte":617}},"notes":[{"message":"`emit` declares `uses {io}` here","span":{"start":{"line":6,"col":28,"byte":266},"end":{"line":6,"col":37,"byte":275}}},{"message":"declaring `io` would violate rule \"handlers never print\"; remove the call instead","span":{"start":{"line":4,"col":1,"byte":179},"end":{"line":4,"col":59,"byte":237}}}],"fixes":[{"title":"declare the effect on `apply_transfer`","applicability":"suggested","edits":[{"span":{"start":{"line":15,"col":52,"byte":552},"end":{"line":15,"col":52,"byte":552}},"insert":" uses {io}"}]}],"explain":"tato explain E0301"}
{"code":"E0301","severity":"error","slug":"effect-not-declared","message":"fn `notify` calls `post`, which uses `net`, but `notify` declares only `uses {io}`","file":"broken_demo.tato","span":{"start":{"line":25,"col":3,"byte":780},"end":{"line":25,"col":12,"byte":789}},"notes":[{"message":"`post` declares `uses {net}` here","span":{"start":{"line":10,"col":42,"byte":338},"end":{"line":10,"col":52,"byte":348}}}],"fixes":[{"title":"declare the effect on `notify`","applicability":"safe","edits":[{"span":{"start":{"line":23,"col":52,"byte":761},"end":{"line":23,"col":52,"byte":761}},"insert":", net"}]}],"explain":"tato explain E0301"}
{"code":"E0204","severity":"error","slug":"non-exhaustive-match","message":"non-exhaustive match on `Event`: missing `OrderCancelled`","file":"broken_demo.tato","span":{"start":{"line":30,"col":9,"byte":906},"end":{"line":30,"col":10,"byte":907}},"notes":[],"fixes":[{"title":"add the missing arms","applicability":"suggested","edits":[{"span":{"start":{"line":32,"col":84,"byte":1077},"end":{"line":32,"col":84,"byte":1077}},"insert":",\n    OrderCancelled(_) => todo()"}]}],"explain":"tato explain E0204"}
{"summary":{"errors":4,"warnings":0,"ok":false}}
[exit 1]
~~~~

## Fix round trip on a temp copy

`tato fix` applies the single `safe` edit (adds `net` to `notify`). Three diagnostics remain and that is the honest
answer: E0601 has no safe fix (the right change is to delete the `emit` call from the handler), the E0301 on
`apply_transfer` is only `suggested` (declaring `io` would break the rule), and the E0204 fix inserts a `todo()` arm
that a human must replace. The committed `broken_demo.tato` is unchanged.

~~~~
$ cp examples/nuthatch/broken_demo.tato /tmp/tato-fix/ && cd /tmp/tato-fix
$ tato fix broken_demo.tato --dry-run
--- broken_demo.tato
+++ broken_demo.tato (fixed)
@@ line 23 @@
+fn notify(msg: Text) -> Result<Unit, Text> uses {io, net} {
@@ line 23 @@
-fn notify(msg: Text) -> Result<Unit, Text> uses {io} {
1 safe edit(s) would be applied
3 diagnostic(s) remain; they need a `suggested` fix or a manual change (run `tato check`)
[exit 1]
$ tato fix broken_demo.tato
applied 1 safe edit(s) to broken_demo.tato
3 diagnostic(s) remain; they need a `suggested` fix or a manual change (run `tato check`)
[exit 1]
$ tato check broken_demo.tato
error[E0601] forbidden-effect: fn `apply_transfer` has effect `io` (transitively, via `emit` -> `io.print`), but rule "handlers never print" forbids `io` in "apply_*"
  --> broken_demo.tato:15:4
   |
15 | fn apply_transfer(balance: Int, amount: Int) -> Int
   |    ^^^^^^^^^^^^^^
   = note: rule "handlers never print" is declared here (broken_demo.tato:4:1)
   = see: tato explain E0601

error[E0301] effect-not-declared: fn `apply_transfer` calls `emit`, which uses `io`, but `apply_transfer` declares no effects
  --> broken_demo.tato:18:3
   |
18 |   emit("debit " + text.from_int(amount));
   |   ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   = note: `emit` declares `uses {io}` here (broken_demo.tato:6:28)
   = note: declaring `io` would violate rule "handlers never print"; remove the call instead (broken_demo.tato:4:1)
   = fix (suggested): declare the effect on `apply_transfer`
   = see: tato explain E0301

error[E0204] non-exhaustive-match: non-exhaustive match on `Event`: missing `OrderCancelled`
  --> broken_demo.tato:30:9
   |
30 |   match e {
   |         ^
   = fix (suggested): add the missing arms
   = see: tato explain E0204

3 error(s) in broken_demo.tato
[exit 1]
$ tato check --json broken_demo.tato
{"code":"E0601","severity":"error","slug":"forbidden-effect","message":"fn `apply_transfer` has effect `io` (transitively, via `emit` -> `io.print`), but rule \"handlers never print\" forbids `io` in \"apply_*\"","file":"broken_demo.tato","span":{"start":{"line":15,"col":4,"byte":504},"end":{"line":15,"col":18,"byte":518}},"notes":[{"message":"rule \"handlers never print\" is declared here","span":{"start":{"line":4,"col":1,"byte":179},"end":{"line":4,"col":59,"byte":237}}}],"fixes":[],"explain":"tato explain E0601"}
{"code":"E0301","severity":"error","slug":"effect-not-declared","message":"fn `apply_transfer` calls `emit`, which uses `io`, but `apply_transfer` declares no effects","file":"broken_demo.tato","span":{"start":{"line":18,"col":3,"byte":579},"end":{"line":18,"col":41,"byte":617}},"notes":[{"message":"`emit` declares `uses {io}` here","span":{"start":{"line":6,"col":28,"byte":266},"end":{"line":6,"col":37,"byte":275}}},{"message":"declaring `io` would violate rule \"handlers never print\"; remove the call instead","span":{"start":{"line":4,"col":1,"byte":179},"end":{"line":4,"col":59,"byte":237}}}],"fixes":[{"title":"declare the effect on `apply_transfer`","applicability":"suggested","edits":[{"span":{"start":{"line":15,"col":52,"byte":552},"end":{"line":15,"col":52,"byte":552}},"insert":" uses {io}"}]}],"explain":"tato explain E0301"}
{"code":"E0204","severity":"error","slug":"non-exhaustive-match","message":"non-exhaustive match on `Event`: missing `OrderCancelled`","file":"broken_demo.tato","span":{"start":{"line":30,"col":9,"byte":911},"end":{"line":30,"col":10,"byte":912}},"notes":[],"fixes":[{"title":"add the missing arms","applicability":"suggested","edits":[{"span":{"start":{"line":32,"col":84,"byte":1082},"end":{"line":32,"col":84,"byte":1082}},"insert":",\n    OrderCancelled(_) => todo()"}]}],"explain":"tato explain E0204"}
{"summary":{"errors":3,"warnings":0,"ok":false}}
[exit 1]
$ diff ~/tato/examples/nuthatch/broken_demo.tato broken_demo.tato
23c23
< fn notify(msg: Text) -> Result<Unit, Text> uses {io} {
---
> fn notify(msg: Text) -> Result<Unit, Text> uses {io, net} {
[exit 1]
~~~~

## Final `cargo test`

38 passed, 0 failed (8 cli.rs, 24 lang.rs, 6 nuthatch.rs). `test result:` lines in order (lib, bin, cli, lang, nuthatch, doctests):

~~~~
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 24 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.13s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.13s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
~~~~
