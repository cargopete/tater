/** Start and size of every stretch between blocks, empty ones included. */
function gaps(blocks: Block[], capacity: number): { start: number; size: number }[] {
  let start = 0;
  const found = blocks.map((block) => {
    const gap = { start, size: block.start - start };
    start = block.start + block.size;
    return gap;
  });
  return [...found, { start, size: capacity - start }];
}

export function largestGap(blocks: Block[], capacity: number): number {
  return Math.max(...gaps(blocks, capacity).map((gap) => gap.size));
}

export function serve(blocks: Block[], capacity: number, request: Request): Result<Block[], AllocError> {
  const { owner } = request;
  const taken = blocks.some((block) => block.owner === owner);
  if (request.kind === "Free") {
    if (!taken) return { ok: false, error: { kind: "NotAllocated", owner } };
    return { ok: true, value: blocks.filter((block) => block.owner !== owner) };
  }
  if (taken) return { ok: false, error: { kind: "AlreadyAllocated", owner } };
  const gap = gaps(blocks, capacity).find((g) => g.size >= request.size);
  if (!gap) return { ok: false, error: { kind: "OutOfMemory", largest: largestGap(blocks, capacity) } };
  const block = { owner, start: gap.start, size: request.size };
  return { ok: true, value: [...blocks, block].sort((a, b) => a.start - b.start) };
}

export function serveAll(capacity: number, requests: Request[]): Result<Block[], AllocError> {
  let blocks: Block[] = [];
  for (const request of requests) {
    const result = serve(blocks, capacity, request);
    if (!result.ok) return result;
    blocks = result.value;
  }
  return { ok: true, value: blocks };
}
