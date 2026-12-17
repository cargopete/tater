## Language tour

```tato skip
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
`examples/events.tato`, which replays a list of events through the `Order` machine.

**Machines** generate a sum type (states are its variants, `Order.Draft` or bare
`Draft` in patterns) and one function per event. The checker rejects unreachable
states (E0501), stuck non-final states (E0502), transitions out of final states (E0503),
duplicate `(state, event)` pairs (E0504), violated `never A ~> B` properties with the
offending path printed (E0505), and unknown states (E0506).

**Rules** `rule "name": forbid effect E in "glob"` fail the build (E0601) when any function
whose name matches the glob (`*`, `?`) has effect E directly or transitively; the
message prints the call chain, e.g. `via \`lookup\` -> \`fetch_rate\` -> \`net.post\``.

