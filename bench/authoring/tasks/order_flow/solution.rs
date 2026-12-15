pub fn step(order: Order, event: Event) -> Result<Order, String> {
    match (order, event) {
        (Order::Draft, Event::Pay) => Ok(Order::Paid),
        (Order::Paid, Event::Ship) => Ok(Order::Shipped),
        (Order::Draft | Order::Paid, Event::Cancel) => Ok(Order::Cancelled),
        _ => Err("invalid transition".to_string()),
    }
}

pub fn replay(events: Vec<Event>) -> Result<Order, String> {
    events.into_iter().try_fold(Order::Draft, step)
}
