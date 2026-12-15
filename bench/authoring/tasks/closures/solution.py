class Stop(Exception):
    def __init__(self, error: EvalError) -> None:
        self.error = error


@dataclass(frozen=True)
class Closure:
    body: Term
    scope: list[Value]


type Value = int | Closure


def number(value: Value) -> int:
    if isinstance(value, Closure):
        raise Stop(NotANumber())
    return value


def run(term: Term, scope: list[Value]) -> Value:
    match term:
        case Lit(value):
            return value
        case Var(index):
            if index >= len(scope):
                raise Stop(Unbound(index))
            return scope[index]
        case Lam(body):
            return Closure(body, scope)
        case App(callee, argument):
            function = run(callee, scope)
            if not isinstance(function, Closure):
                raise Stop(NotAFunction())
            return run(function.body, [run(argument, scope), *function.scope])
        case Sum(left, right):
            return number(run(left, scope)) + number(run(right, scope))
        case IfZero(condition, zero, other):
            return run(zero if number(run(condition, scope)) == 0 else other, scope)


def evaluate(term: Term) -> Result[int, EvalError]:
    try:
        return Ok(number(run(term, [])))
    except Stop as stop:
        return Err(stop.error)
