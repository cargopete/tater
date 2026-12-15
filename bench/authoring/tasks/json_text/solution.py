def show(json: Json, newline: str | None) -> str:
    """`newline` is the line break that closes this value, or None when printing on one line."""
    inner = None if newline is None else newline + "  "

    def wrap(start: str, parts: list[str], end: str) -> str:
        if not parts:
            return start + end
        return start + (inner or "") + ("," + (inner or "")).join(parts) + (newline or "") + end

    match json:
        case Null():
            return "null"
        case Flag(value):
            return "true" if value else "false"
        case Number(number):
            return str(number)
        case Str(text):
            return f'"{text}"'
        case Arr(items):
            return wrap("[", [show(item, inner) for item in items], "]")
        case Obj(fields):
            colon = ":" if newline is None else ": "
            return wrap("{", [f'"{f.key}"{colon}{show(f.value, inner)}' for f in fields], "}")


def compact(json: Json) -> str:
    return show(json, None)


def pretty(json: Json) -> str:
    return show(json, "\n")
