## machines

Machines declare states and events. The checker verifies reachability, stuck
states, terminal states and `never` paths. Events return Result<Machine, Text>:
an event in the wrong state returns Err.

```tato
machine Order {
  states Draft, Paid, Cancelled
  initial Draft
  final Paid, Cancelled
  on pay: Draft -> Paid
  on cancel: Draft -> Cancelled
  never Cancelled ~> Paid
}
test "pay" {
  assert(Order.pay(Order.Draft)? == Order.Paid);
  assert(is_err(Order.pay(Order.Cancelled)))
}
```
