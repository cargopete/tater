## pitfalls

Only `///` documentation directly above an item is allowed. No `//` or `/* */`.
The following examples are deliberately wrong; each fence names its diagnostic.

```tato E0104
// ordinary comments are rejected
fn value() -> Int { 1 }
```

There are no loops. Write a recursive function instead.

```tato E0101
fn value() -> Int { while true { 1 } }
```

There is no assignment or mutation. Bind a new value with `let`.

```tato E0101
fn value() -> Int { let n = 1; n = 2; n }
```

Every block needs a final expression. Use `()` for a Unit value.

```tato E0108
fn value() -> Unit { let n = 1; }
```
