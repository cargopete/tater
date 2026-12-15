export function step(order: Order, event: Event): Result<Order, string> {
  if (order.kind === "Draft" && event.kind === "Pay") return { ok: true, value: { kind: "Paid" } };
  if (order.kind === "Paid" && event.kind === "Ship") return { ok: true, value: { kind: "Shipped" } };
  if ((order.kind === "Draft" || order.kind === "Paid") && event.kind === "Cancel") return { ok: true, value: { kind: "Cancelled" } };
  return { ok: false, error: "invalid transition" };
}

export function replay(events: Event[]): Result<Order, string> {
  let order: Order = { kind: "Draft" };
  for (const event of events) {
    const moved = step(order, event);
    if (!moved.ok) return moved;
    order = moved.value;
  }
  return { ok: true, value: order };
}
