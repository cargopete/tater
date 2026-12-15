pub fn subtotal(items: Vec<Item>) -> i64 {
    items.iter().map(|item| item.unit_cents * item.qty).sum()
}

pub fn total(items: Vec<Item>, coupon: Coupon) -> i64 {
    let before = subtotal(items);
    let off = match coupon {
        Coupon::NoCoupon => 0,
        Coupon::PercentOff(percent) => before * percent / 100,
        Coupon::CentsOff(cents) => cents,
    };
    (before - off).max(0)
}
