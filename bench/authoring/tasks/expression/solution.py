def evaluate(e: Expr) -> Result[int, str]:
    match e:
        case Num(value):
            return Ok(value)
        case Neg(inner):
            got = evaluate(inner)
            return Ok(-got.value) if isinstance(got, Ok) else got
        case Add(left, right) | Mul(left, right) | Div(left, right):
            a, b = evaluate(left), evaluate(right)
            if isinstance(a, Err):
                return a
            if isinstance(b, Err):
                return b
            if isinstance(e, Add):
                return Ok(a.value + b.value)
            if isinstance(e, Mul):
                return Ok(a.value * b.value)
            if b.value == 0:
                return Err("division by zero")
            size = abs(a.value) // abs(b.value)
            return Ok(size if (a.value < 0) == (b.value < 0) else -size)


def depth(e: Expr) -> int:
    match e:
        case Num():
            return 1
        case Neg(inner):
            return 1 + depth(inner)
        case Add(left, right) | Mul(left, right) | Div(left, right):
            return 1 + max(depth(left), depth(right))
