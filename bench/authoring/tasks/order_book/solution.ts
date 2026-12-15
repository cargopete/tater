export function buy(asks: Ask[], qty: number, limit: number): Fill {
  let filled = 0;
  let cost = 0;
  const left: Ask[] = [];
  for (const ask of asks) {
    const taken = ask.price <= limit ? Math.min(ask.qty, qty - filled) : 0;
    filled += taken;
    cost += taken * ask.price;
    if (taken < ask.qty) left.push({ price: ask.price, qty: ask.qty - taken });
  }
  return { filled, cost, asks: left };
}
