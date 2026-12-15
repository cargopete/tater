type Value = number | { body: Term; scope: Value[] };

class Stop extends Error {
  readonly reason: EvalError;

  constructor(reason: EvalError) {
    super(reason.kind);
    this.reason = reason;
  }
}

function toNumber(value: Value): number {
  if (typeof value !== "number") throw new Stop({ kind: "NotANumber" });
  return value;
}

function run(term: Term, scope: Value[]): Value {
  switch (term.kind) {
    case "Lit":
      return term.value;
    case "Var": {
      const value = scope[term.index];
      if (value === undefined) throw new Stop({ kind: "Unbound", index: term.index });
      return value;
    }
    case "Lam":
      return { body: term.body, scope };
    case "App": {
      const callee = run(term.callee, scope);
      if (typeof callee === "number") throw new Stop({ kind: "NotAFunction" });
      return run(callee.body, [run(term.argument, scope), ...callee.scope]);
    }
    case "Sum":
      return toNumber(run(term.left, scope)) + toNumber(run(term.right, scope));
    case "IfZero":
      return run(toNumber(run(term.condition, scope)) === 0 ? term.zero : term.other, scope);
  }
}

export function evaluate(term: Term): Result<number, EvalError> {
  try {
    return { ok: true, value: toNumber(run(term, [])) };
  } catch (error) {
    if (error instanceof Stop) return { ok: false, error: error.reason };
    throw error;
  }
}
