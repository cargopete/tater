export function buildOrder(count: number, edges: Edge[]): Result<number[], OrderError> {
  const order: number[] = [];
  const waiting = new Set(Array.from({ length: count }, (_, i) => i));
  while (waiting.size > 0) {
    const next = [...waiting].find((p) => !edges.some((e) => e.after === p && waiting.has(e.before)));
    if (next === undefined) return { ok: false, error: { kind: "Cycle", stuck: [...waiting] } };
    order.push(next);
    waiting.delete(next);
  }
  return { ok: true, value: order };
}
