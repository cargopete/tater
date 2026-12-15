# tato v0.1, Phase 1 report

Date: 2026-12-11. Built with `cargo build --release` (ok, no warnings; `cargo clippy --all-targets` clean). Binary: `target/release/tato`.

## cargo test

32 passed, 0 failed, 0 ignored (8 in tests/cli.rs, 24 in tests/lang.rs). Final `test result:` lines, in order (lib unit, bin unit, cli.rs, lang.rs, doctests):

```
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 24 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.12s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

## `tato check examples/shop.tato`

```
$ tato check examples/shop.tato
ok: shop.tato checks clean (8 items)
[exit 0]
```

## `tato test examples/shop.tato`

```
$ tato test examples/shop.tato
test "paid orders ship, cancelled orders do not" ... ok
test result: ok. 1 passed; 0 failed
[exit 0]
```

## `tato run examples/shop.tato`

```
$ tato run examples/shop.tato
[net.post stub] would POST 500 to https://pay.example/charge
checkout ok, order state:
Paid
=> Ok(())
[exit 0]
```

## `tato view examples/shop.tato`

```
$ tato view examples/shop.tato
type Money = { cents: Int }

machine Order
  states  Draft, Paid, Shipped, Cancelled
  initial Draft
  final   Shipped, Cancelled
  on pay: Draft -> Paid
  on ship: Paid -> Shipped
  on cancel: Draft -> Cancelled
  on cancel: Paid -> Cancelled
  never Cancelled ~> Shipped
  fn Order.pay(s: Order) -> Result<Order, Text>  [pure]
  fn Order.ship(s: Order) -> Result<Order, Text>  [pure]
  fn Order.cancel(s: Order) -> Result<Order, Text>  [pure]

rule "pricing stays pure": forbid effect net in "price_*"

/// Total price for a line item.
fn price_total(unit: Money, qty: Int) -> Money  [pure]
  requires qty > 0
  requires unit.cents >= 0
  ensures result.cents >= unit.cents

fn charge(amount: Money) -> Result<Unit, Text>  [uses {net}]

fn checkout(order: Order, unit: Money, qty: Int) -> Result<Order, Text>  [uses {net}]

/// Entry point for `tato run` (added to the spec example).
fn main() -> Result<Unit, Text>  [uses {io, net}]

tests
  test "paid orders ship, cancelled orders do not"
[exit 0]
```

## `tato check --json` on a broken copy

Broken copy = examples/shop.tato with `uses {net}` removed from `checkout` and a transition `on reopen: Cancelled -> Draft` added (written to /tmp/shop_broken.tato).

```
$ tato check --json /tmp/shop_broken.tato
{"code":"E0503","severity":"error","slug":"transition-from-final","message":"transition `reopen` leaves `Cancelled`, which is a final state","file":"shop_broken.tato","span":{"start":{"line":11,"col":3,"byte":245},"end":{"line":11,"col":32,"byte":274}},"notes":[{"message":"`Cancelled` is declared final here","span":{"start":{"line":6,"col":18,"byte":119},"end":{"line":6,"col":27,"byte":128}}}],"fixes":[],"explain":"tato explain E0503"}
{"code":"E0505","severity":"error","slug":"never-violated","message":"`never Cancelled ~> Shipped` is violated by the path Cancelled --reopen--> Draft --pay--> Paid --ship--> Shipped","file":"shop_broken.tato","span":{"start":{"line":12,"col":3,"byte":277},"end":{"line":12,"col":29,"byte":303}},"notes":[{"message":"the path starts with this transition","span":{"start":{"line":11,"col":3,"byte":245},"end":{"line":11,"col":32,"byte":274}}}],"fixes":[],"explain":"tato explain E0505"}
{"code":"E0301","severity":"error","slug":"effect-not-declared","message":"fn `checkout` calls `charge`, which uses `net`, but `checkout` declares no effects","file":"shop_broken.tato","span":{"start":{"line":29,"col":3,"byte":762},"end":{"line":29,"col":33,"byte":792}},"notes":[{"message":"`charge` declares `uses {net}` here","span":{"start":{"line":24,"col":48,"byte":615},"end":{"line":24,"col":58,"byte":625}}}],"fixes":[{"title":"declare the effect on `checkout`","applicability":"safe","edits":[{"span":{"start":{"line":28,"col":72,"byte":757},"end":{"line":28,"col":72,"byte":757}},"insert":" uses {net}"}]}],"explain":"tato explain E0301"}
{"summary":{"errors":3,"warnings":0,"ok":false}}
[exit 1]
```

The spec's own golden sample (`uses {net}` removed from `checkout` only) is `tests/golden/shop.tato`; its output matches the spec byte-for-byte (test `golden_matches_spec_sample`).

## Not done / notes

- `None`, `Ok(x)`, `Err(e)` and `[]` leave one side of their type open (a hole that unifies with anything) instead of full inference; documented in README.
- `main` was appended to examples/shop.tato (the spec example has none), so `tato run` has something to run. Lines 1-36 are the spec program verbatim.
- List helpers chosen: list literal `[a, b]`, `list.len`, `list.get` (-> Option), `list.push` (returns new list); iteration by recursion. Also `text.from_int`, `text.len`, `todo()`.
- Only errors exist so far (no warnings); `warnings` is always 0 in the summary.
