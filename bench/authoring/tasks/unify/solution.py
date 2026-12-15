class Stop(Exception):
    def __init__(self, error: UnifyError) -> None:
        self.error = error


def resolve(bindings: dict[int, Term], term: Term) -> Term:
    match term:
        case Var(id):
            return resolve(bindings, bindings[id]) if id in bindings else term
        case Fun(name, args):
            return Fun(name, [resolve(bindings, arg) for arg in args])


def solve(bindings: dict[int, Term], left: Term, right: Term) -> None:
    left, right = resolve(bindings, left), resolve(bindings, right)
    match left, right:
        case Var(a), Var(b):
            if a != b:
                bindings[max(a, b)] = Var(min(a, b))
        case (Var(id), Fun() as term) | (Fun() as term, Var(id)):
            if id in variables(term):
                raise Stop(Occurs(id))
            bindings[id] = term
        case Fun(name, args), Fun(other, others):
            if name != other or len(args) != len(others):
                raise Stop(Clash())
            for mine, theirs in zip(args, others):
                solve(bindings, mine, theirs)


def unified(left: Term, right: Term) -> Result[Term, UnifyError]:
    bindings: dict[int, Term] = {}
    try:
        solve(bindings, left, right)
    except Stop as stop:
        return Err(stop.error)
    return Ok(resolve(bindings, left))


def variables(term: Term) -> list[int]:
    match term:
        case Var(id):
            return [id]
        case Fun(_, args):
            return list(dict.fromkeys(id for arg in args for id in variables(arg)))
