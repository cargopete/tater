## syntax

Values are immutable. Blocks end in an expression without a semicolon; that is
their value. Use recursion instead of loops. Both branches of `if` are required.
Names are snake_case for values and UpperCamelCase for types and variants.
Built-in types: Int (signed 64-bit), Bool, Text, Unit, List<T>, Option<T>, Result<T, E>.
There are no implicit conversions, null, user generics, imports or closures.

```tato
/// A record and a sum type.
type Money = { cents: Int }
type Choice = Skip | Take(Int)
fn price(unit: Money, qty: Int) -> Money {
  Money { cents: unit.cents * qty }
}
fn chosen(c: Choice) -> Int {
  match c { Skip => 0, Take(n) => n }
}
fn sum(xs: List<Int>, i: Int) -> Int {
  match list.get(xs, i) {
    None => 0,
    Some(n) => n + sum(xs, i + 1)
  }
}
fn positive(n: Int) -> Result<Int, Text> {
  if n > 0 { Ok(n) } else { Err("not positive") }
}
fn doubled(n: Int) -> Result<Int, Text> {
  let value = positive(n)?;
  Ok(value * 2)
}
test "values" {
  let xs: List<Int> = list.push([1, 2], 3);
  assert(sum(xs, 0) == 6);
  assert(price(Money { cents: 5 }, chosen(Take(2))).cents == 10);
  assert(doubled(2)? == 4)
}
```

`?` unwraps Ok or returns Err from a Result function; in tests Err fails the test.
Matches must be exhaustive. For Int, Text, Bool or records include a `_` arm.
`list.get` returns Option; `list.push` returns a new list. `list.len`, `text.len`
and `text.from_int` are built-ins. Text concatenation uses `+`. Unit is `()`.
