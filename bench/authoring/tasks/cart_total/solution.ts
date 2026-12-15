export function subtotal(items: Item[]): number {
  return items.reduce((sum, item) => sum + item.unitCents * item.qty, 0);
}

export function total(items: Item[], coupon: Coupon): number {
  const before = subtotal(items);
  switch (coupon.kind) {
    case "NoCoupon":
      return before;
    case "PercentOff":
      return Math.max(0, before - Math.floor((before * coupon.percent) / 100));
    case "CentsOff":
      return Math.max(0, before - coupon.cents);
  }
}
