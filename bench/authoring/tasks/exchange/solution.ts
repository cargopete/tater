function best(resting: Order[], side: Side["kind"]): Order | null {
  let found: Order | null = null;
  for (const order of resting) {
    if (order.side.kind !== side) continue;
    if (!found || (side === "Buy" ? order.price > found.price : order.price < found.price)) found = order;
  }
  return found;
}

export function bestPrice(market: Market, side: Side): number | null {
  return best(market.resting, side.kind)?.price ?? null;
}

export function cancel(market: Market, id: number): Market {
  return { ...market, resting: market.resting.filter((order) => order.id !== id) };
}

export function place(market: Market, order: Order): Market {
  let resting = market.resting;
  const trades = [...market.trades];
  const buying = order.side.kind === "Buy";
  let left = order.qty;
  while (left > 0) {
    const other = best(resting, buying ? "Sell" : "Buy");
    if (!other || (buying ? other.price > order.price : other.price < order.price)) break;
    const qty = Math.min(left, other.qty);
    const [buyId, sellId] = buying ? [order.id, other.id] : [other.id, order.id];
    trades.push({ buyId, sellId, price: other.price, qty });
    resting = resting.flatMap((o) => (o !== other ? [o] : o.qty > qty ? [{ ...o, qty: o.qty - qty }] : []));
    left -= qty;
  }
  return { resting: left > 0 ? [...resting, { ...order, qty: left }] : resting, trades };
}
