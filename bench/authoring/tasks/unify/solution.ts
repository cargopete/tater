class Stop extends Error {
  readonly reason: UnifyError;

  constructor(reason: UnifyError) {
    super(reason.kind);
    this.reason = reason;
  }
}

type Bindings = Map<number, Term>;

function resolve(bindings: Bindings, term: Term): Term {
  if (term.kind === "Fun") return { ...term, args: term.args.map((arg) => resolve(bindings, arg)) };
  const bound = bindings.get(term.id);
  return bound ? resolve(bindings, bound) : term;
}

function bind(bindings: Bindings, id: number, term: Term): void {
  if (variables(term).includes(id)) throw new Stop({ kind: "Occurs", id });
  bindings.set(id, term);
}

function solve(bindings: Bindings, left: Term, right: Term): void {
  const a = resolve(bindings, left);
  const b = resolve(bindings, right);
  if (a.kind === "Var" && b.kind === "Var") {
    if (a.id !== b.id) bind(bindings, Math.max(a.id, b.id), a.id < b.id ? a : b);
  } else if (a.kind === "Var") {
    bind(bindings, a.id, b);
  } else if (b.kind === "Var") {
    bind(bindings, b.id, a);
  } else {
    if (a.name !== b.name || a.args.length !== b.args.length) throw new Stop({ kind: "Clash" });
    a.args.forEach((arg, i) => solve(bindings, arg, b.args[i]!));
  }
}

export function unified(left: Term, right: Term): Result<Term, UnifyError> {
  const bindings: Bindings = new Map();
  try {
    solve(bindings, left, right);
  } catch (error) {
    if (error instanceof Stop) return { ok: false, error: error.reason };
    throw error;
  }
  return { ok: true, value: resolve(bindings, left) };
}

export function variables(term: Term): number[] {
  return term.kind === "Var" ? [term.id] : [...new Set(term.args.flatMap(variables))];
}
