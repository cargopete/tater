export function level(stock: Stock[], sku: number): number {
  return stock.find((entry) => entry.sku === sku)?.qty ?? 0;
}

function store(stock: Stock[], sku: number, qty: number): Stock[] {
  if (!stock.some((entry) => entry.sku === sku)) return [...stock, { sku, qty }];
  return stock.map((entry) => (entry.sku === sku ? { sku, qty } : entry));
}

export function apply(stock: Stock[], movement: Movement): Result<Stock[], LedgerError> {
  const { sku, qty } = movement;
  const before = level(stock, sku);
  switch (movement.kind) {
    case "Received":
      return { ok: true, value: store(stock, sku, before + qty) };
    case "Counted":
      return { ok: true, value: store(stock, sku, qty) };
    case "Sold":
      if (before < qty) return { ok: false, error: { kind: "Oversold", sku, missing: qty - before } };
      return { ok: true, value: store(stock, sku, before - qty) };
  }
}

export function replay(movements: Movement[]): Result<Stock[], LedgerError> {
  let stock: Stock[] = [];
  for (const movement of movements) {
    const applied = apply(stock, movement);
    if (!applied.ok) return applied;
    stock = applied.value;
  }
  return { ok: true, value: stock };
}
