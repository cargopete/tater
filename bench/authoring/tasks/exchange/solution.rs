fn best(resting: &[Order], side: &Side) -> Option<usize> {
    let mine = resting.iter().enumerate().filter(|(_, order)| order.side == *side);
    mine.min_by_key(|(_, order)| if *side == Side::Sell { order.price } else { -order.price }).map(|(i, _)| i)
}

pub fn best_price(market: Market, side: Side) -> Option<i64> {
    best(&market.resting, &side).map(|i| market.resting[i].price)
}

pub fn cancel(mut market: Market, id: i64) -> Market {
    market.resting.retain(|order| order.id != id);
    market
}

pub fn place(mut market: Market, mut order: Order) -> Market {
    let buying = order.side == Side::Buy;
    let other_side = if buying { Side::Sell } else { Side::Buy };
    while order.qty > 0 {
        let Some(i) = best(&market.resting, &other_side) else { break };
        let other = &mut market.resting[i];
        if if buying { other.price > order.price } else { other.price < order.price } {
            break;
        }
        let qty = order.qty.min(other.qty);
        let (buy_id, sell_id) = if buying { (order.id, other.id) } else { (other.id, order.id) };
        market.trades.push(Trade { buy_id, sell_id, price: other.price, qty });
        order.qty -= qty;
        other.qty -= qty;
        if other.qty == 0 {
            market.resting.remove(i);
        }
    }
    if order.qty > 0 {
        market.resting.push(order);
    }
    market
}
