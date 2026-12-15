const NEEDS = { Push: 0, Plus: 2, Times: 2, Dup: 1, Drop: 1, Swap: 2 };

export function run(ops: Op[]): Result<number[], VmError> {
  let stack: number[] = [];
  for (const [at, op] of ops.entries()) {
    if (stack.length < NEEDS[op.kind]) return { ok: false, error: { kind: "Underflow", at } };
    const rest = stack.slice(0, stack.length - NEEDS[op.kind]);
    const [a, b] = stack.slice(rest.length);
    switch (op.kind) {
      case "Push":
        stack = [...rest, op.value];
        break;
      case "Plus":
        stack = [...rest, a + b];
        break;
      case "Times":
        stack = [...rest, a * b];
        break;
      case "Dup":
        stack = [...rest, a, a];
        break;
      case "Drop":
        stack = rest;
        break;
      case "Swap":
        stack = [...rest, b, a];
        break;
    }
  }
  return { ok: true, value: stack };
}
