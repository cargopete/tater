# Standard library: numbers and `math`

tato has one number type, `Int`: a signed 64-bit integer. Arithmetic is checked. Overflow and division by zero
stop the program with E0406; they never wrap and never give a special value.

## Operators

| Operator | Meaning |
|---|---|
| `+` `-` `*` | checked add, subtract, multiply |
| `/` | integer division, truncated toward zero |
| `%` | remainder of `/`, so it takes the sign of the left operand: `-7 % 3 == -1`, `7 % -3 == 1` |

`%` binds like `*` and `/`. `x % 0` is E0406 "division by zero". `Int.MIN % -1` is E0406 "integer overflow", as `/` is.
`a == (a / b) * b + a % b` whenever `b != 0` and the division does not overflow.

## `math`

`math` is a pure namespace (no effect needs declaring), like `list` and `text`. All arguments and results are `Int`.

| Function | Result |
|---|---|
| `math.abs(x)` | absolute value; E0406 for the smallest Int |
| `math.min(a, b)`, `math.max(a, b)` | smaller or larger |
| `math.clamp(x, lo, hi)` | `x` limited to `lo..=hi`; E0406 if `lo > hi` |
| `math.pow(base, exp)` | `base` to the power `exp`; E0406 on overflow or a negative `exp`. `pow(0, 0) == 1` |
| `math.gcd(a, b)` | greatest common divisor, never negative; `gcd(0, 0) == 0` |
| `math.lcm(a, b)` | least common multiple, never negative; `lcm(0, x) == 0`; E0406 on overflow |

### Checked variants

For input that comes from outside, a failing program is the wrong answer. These return `Result<Int, Text>` and
never fail with E0406:

`math.checked_add`, `checked_sub`, `checked_mul`, `checked_div`, `checked_rem`, `checked_pow`, `checked_abs`, `checked_lcm`.

The `Err` text is one of `integer overflow`, `division by zero` or `negative exponent` (`checked_pow` only), and is
the same text the matching E0406 message uses.

```tato
fn share(total: Int, people: Int) -> Result<Int, Text> {
    math.checked_div(total, people)
}
```

## Decision: no `Float`, no decimal type (for now)

Recorded for issue #108. There is no floating-point type today, and none is added by this change.

- **Determinism.** tato programs must give the same output on every platform. IEEE 754 `f64` add, multiply and
  divide are deterministic, but printing is not something to leave to a platform's formatter, `NaN` breaks `==`
  (`x == x` is false, so a derived equality, `assert` and `never` rules stop being total), and `-0.0 == 0.0` while
  printing differently. Each of these needs a language rule before a `Float` could ship.
- **JSON.** `NaN` and infinities have no JSON encoding, so a `Float` would need a defined failure there.
- **Money and rates** are the usual need. `Int` in minor units (cents) is exact, and `%`, `math.*` and `/` cover
  averages (`total / n` with `total % n` for the leftover) and percentages (`amount * rate / 100`).

If a number type is added later, the proposal is a **fixed-scale decimal** (an `Int` count of a type-declared
scale, exact, ordered, with a total `==` and one canonical text form, and no `NaN`), before any binary `Float`.
A `Float` would need all of these: shortest round-trip printing that is the same on Linux and macOS in CI (so
`0.1 + 0.2` prints `0.30000000000000004` everywhere), `NaN` defined as an E0406 result of any operation that would
produce it (so it never exists as a value), and a JSON rule. Until that is built and tested, `Float` stays out.

## Native code

`%` is supported by `tato run --jit`. Calls to `math.*` are not yet native, so a function that calls them runs on the
interpreter, with the same results.
