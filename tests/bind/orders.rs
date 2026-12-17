//! Fixture crate for `tato bind`: one annotated record, sum types, and functions.

#![allow(dead_code)]

#[tato]
/// A line item on an order.
pub struct Item {
    pub sku: String,
    pub qty: i64,
    pub discount: Option<i64>,
}

#[tato]
pub struct Order {
    pub id: i64,
    pub items: Vec<Item>,
    pub note: Option<String>,
    pub paid: bool,
}

#[tato]
/// The state of an order.
pub enum Status {
    Draft,
    Paid,
    Cancelled,
}

#[tato]
pub enum Event {
    Pay(i64),
    Ship(Item, String),
    Cancel,
}

#[tato]
/// Check out a cart.
pub fn checkout(order: Order, events: Vec<Event>) -> Result<Order, String> {
    let _ = (order, events);
    unimplemented!()
}

#[tato]
pub fn lookup(id: i64) -> Option<Item> {
    let _ = id;
    None
}
