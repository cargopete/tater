## rules

Rules forbid effects in functions matched by name (`*` any characters, `?` one).
They also catch effects reached transitively through callees: E0601.

```tato
rule "pricing stays pure": forbid effect net in "price_*"
fn price_total(qty: Int) -> Int { qty * 10 }
```
