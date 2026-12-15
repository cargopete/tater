export function evaluate(e: Expr): Result<number, string> {
  switch (e.kind) {
    case "Num":
      return { ok: true, value: e.value };
    case "Neg": {
      const inner = evaluate(e.inner);
      return inner.ok ? { ok: true, value: -inner.value } : inner;
    }
    default: {
      const left = evaluate(e.left);
      if (!left.ok) return left;
      const right = evaluate(e.right);
      if (!right.ok) return right;
      if (e.kind === "Add") return { ok: true, value: left.value + right.value };
      if (e.kind === "Mul") return { ok: true, value: left.value * right.value };
      if (right.value === 0) return { ok: false, error: "division by zero" };
      return { ok: true, value: Math.trunc(left.value / right.value) };
    }
  }
}

export function depth(e: Expr): number {
  switch (e.kind) {
    case "Num":
      return 1;
    case "Neg":
      return 1 + depth(e.inner);
    default:
      return 1 + Math.max(depth(e.left), depth(e.right));
  }
}
