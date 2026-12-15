pub fn buy(asks: Vec<Ask>, qty: i64, limit: i64) -> Fill {
    let mut fill = Fill { filled: 0, cost: 0, asks: vec![] };
    for ask in asks {
        let taken = if ask.price <= limit { ask.qty.min(qty - fill.filled) } else { 0 };
        fill.filled += taken;
        fill.cost += taken * ask.price;
        if taken < ask.qty {
            fill.asks.push(Ask { price: ask.price, qty: ask.qty - taken });
        }
    }
    fill
}
