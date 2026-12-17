## contracts

Contracts are pure Bool expressions, checked at runtime, not statically proved.
`requires` checks arguments; `ensures` checks the return value named `result`.

```tato
fn increment(n: Int) -> Int
  requires n >= 0
  ensures result > n
{ n + 1 }
test "increment" { assert(increment(2) == 3) }
```

A failed requires is E0403; a failed ensures is E0404. Integer overflow and
reaching `todo()` stop execution with E0406. `todo()` is a hole, not a solution.
