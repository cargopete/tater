def step(order: Order, event: Event) -> Result[Order, str]:
    match order, event:
        case Draft(), Pay():
            return Ok(Paid())
        case Paid(), Ship():
            return Ok(Shipped())
        case (Draft() | Paid()), Cancel():
            return Ok(Cancelled())
    return Err("invalid transition")


def replay(events: list[Event]) -> Result[Order, str]:
    order: Order = Draft()
    for event in events:
        moved = step(order, event)
        if isinstance(moved, Err):
            return moved
        order = moved.value
    return Ok(order)
