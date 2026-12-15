def best(market: Market, side: Side) -> Order | None:
    orders = [o for o in market.resting if o.side == side]
    return min(orders, key=lambda o: o.price if side == Sell() else -o.price, default=None)


def best_price(market: Market, side: Side) -> int | None:
    order = best(market, side)
    return order.price if order else None


def cancel(market: Market, id: int) -> Market:
    return Market([o for o in market.resting if o.id != id], market.trades)


def place(market: Market, order: Order) -> Market:
    resting, trades, left = list(market.resting), list(market.trades), order.qty
    buying = order.side == Buy()
    while left > 0:
        other = best(Market(resting, trades), Sell() if buying else Buy())
        if other is None or (other.price > order.price if buying else other.price < order.price):
            break
        qty = min(left, other.qty)
        trades.append(Trade(order.id, other.id, other.price, qty) if buying else Trade(other.id, order.id, other.price, qty))
        rest = [Order(other.id, other.side, other.price, other.qty - qty)] if other.qty > qty else []
        at = resting.index(other)
        resting[at : at + 1] = rest
        left -= qty
    if left > 0:
        resting.append(Order(order.id, order.side, order.price, left))
    return Market(resting, trades)
