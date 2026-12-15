def build_order(count: int, edges: list[Edge]) -> Result[list[int], OrderError]:
    order: list[int] = []
    waiting = set(range(count))
    while waiting:
        blocked = {e.after for e in edges if e.before in waiting}
        ready = waiting - blocked
        if not ready:
            return Err(Cycle(sorted(waiting)))
        order.append(min(ready))
        waiting.remove(min(ready))
    return Ok(order)
