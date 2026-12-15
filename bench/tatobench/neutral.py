"""Types, signatures and values written once and rendered in four languages.

Every authoring task is declared in one small notation. The interface shown to the model and the
hidden tests are both generated from it, so no language gets a friendlier interface or an easier test.

    type    Coupon = NoCoupon | PercentOff(percent: Int)      Line = { name: Text, qty: Int }
    fn      total(lines: List<Line>, coupon: Coupon) -> Result<Int, Text>
    value   total([Line { name: "tea", qty: 2 }], PercentOff(10))      Ok(450)      None      [1, -2]
"""

import json
import re
from collections.abc import Callable
from dataclasses import dataclass, field

TOKEN = re.compile(r'\s*(?:(-?\d+)|("(?:[^"\\]|\\.)*")|([A-Za-z_][A-Za-z0-9_]*)|(->|[{}()\[\],:|=<>]))')


class NotationError(Exception):
    pass


@dataclass(frozen=True)
class Type:
    name: str
    args: tuple[Type, ...] = ()


@dataclass(frozen=True)
class Decl:
    """A record (`fields`) or a sum type (`variants`, each with named payload fields)."""

    name: str
    fields: tuple[tuple[str, Type], ...] = ()
    variants: tuple[tuple[str, tuple[tuple[str, Type], ...]], ...] = ()


@dataclass(frozen=True)
class Fn:
    name: str
    params: tuple[tuple[str, Type], ...]
    ret: Type


# Values: int, bool, str, list, or one of these.
@dataclass(frozen=True)
class Ctor:
    """`Pay`, `Some(3)`, `PercentOff(10)`."""

    name: str
    args: tuple[object, ...] = ()


@dataclass(frozen=True)
class Rec:
    name: str
    fields: tuple[tuple[str, object], ...]


@dataclass(frozen=True)
class CallExpr:
    name: str
    args: tuple[object, ...]


class Reader:
    def __init__(self, text: str) -> None:
        self.text = text
        self.toks: list[str] = []
        self.i = pos = 0
        while text[pos:].strip():
            m = TOKEN.match(text, pos)
            if not m:
                raise NotationError(f"cannot read {text!r} at {text[pos:]!r}")
            self.toks.append(m.group(m.lastindex or 0))
            pos = m.end()

    def peek(self) -> str | None:
        return self.toks[self.i] if self.i < len(self.toks) else None

    def next(self) -> str:
        tok = self.peek()
        if tok is None:
            raise NotationError(f"unexpected end of {self.text!r}")
        self.i += 1
        return tok

    def eat(self, want: str) -> None:
        if (got := self.next()) != want:
            raise NotationError(f"expected {want!r}, found {got!r} in {self.text!r}")

    def list_of[T](self, item: Callable[[], T], close: str) -> tuple[T, ...]:
        out = []
        while self.peek() != close:
            out.append(item())
            if self.peek() != close:
                self.eat(",")
        self.eat(close)
        return tuple(out)

    def done(self) -> None:
        if self.peek() is not None:
            raise NotationError(f"trailing {self.peek()!r} in {self.text!r}")

    def type(self) -> Type:
        name = self.next()
        if self.peek() != "<":
            return Type(name)
        self.eat("<")
        return Type(name, self.list_of(self.type, ">"))

    def named(self) -> tuple[str, Type]:
        name = self.next()
        self.eat(":")
        return name, self.type()

    def variant(self) -> tuple[str, tuple[tuple[str, Type], ...]]:
        name = self.next()
        if self.peek() != "(":
            return name, ()
        self.eat("(")
        return name, self.list_of(self.named, ")")

    def value(self) -> object:
        tok = self.next()
        if tok == "[":
            return list(self.list_of(self.value, "]"))
        if tok[0] == '"':
            return json.loads(tok)
        if tok in ("true", "false"):
            return tok == "true"
        if re.fullmatch(r"-?\d+", tok):
            return int(tok)
        if self.peek() == "{":
            self.eat("{")

            def pair() -> tuple[str, object]:
                key = self.next()
                self.eat(":")
                return key, self.value()

            return Rec(tok, self.list_of(pair, "}"))
        args: tuple[object, ...] = ()
        if self.peek() == "(":
            self.eat("(")
            args = self.list_of(self.value, ")")
        return Ctor(tok, args) if tok[0].isupper() else CallExpr(tok, args)


def parse_decl(text: str) -> Decl:
    r = Reader(text)
    name = r.next()
    r.eat("=")
    if r.peek() == "{":
        r.eat("{")
        decl = Decl(name, fields=r.list_of(r.named, "}"))
    else:
        variants = [r.variant()]
        while r.peek() == "|":
            r.eat("|")
            variants.append(r.variant())
        decl = Decl(name, variants=tuple(variants))
    r.done()
    return decl


def parse_fn(text: str) -> Fn:
    r = Reader(text)
    name = r.next()
    r.eat("(")
    params = r.list_of(r.named, ")")
    r.eat("->")
    fn = Fn(name, params, r.type())
    r.done()
    return fn


def parse_value(text: str) -> object:
    r = Reader(text)
    v = r.value()
    r.done()
    return v


def camel(name: str) -> str:
    head, *rest = name.split("_")
    return head + "".join(w.capitalize() for w in rest)


def uses(t: Type, name: str) -> bool:
    return t.name == name or any(uses(a, name) for a in t.args)


@dataclass
class Interface:
    decls: list[Decl]
    fns: list[Fn]
    # variant name -> (type name, payload)
    variants: dict[str, tuple[str, tuple[tuple[str, Type], ...]]] = field(init=False)

    def __post_init__(self) -> None:
        self.variants = {v: (d.name, payload) for d in self.decls for v, payload in d.variants}
        if len(self.variants) != sum(len(d.variants) for d in self.decls):
            raise NotationError("variant names must be unique across a task: tato requires it")

    def fn(self, name: str) -> Fn:
        return next(f for f in self.fns if f.name == name)

    def has_result(self) -> bool:
        return any(uses(t, "Result") for f in self.fns for t in (f.ret, *(p for _, p in f.params)))


TYPE_NAMES = {
    "tato": {},
    "python": {"Int": "int", "Bool": "bool", "Text": "str"},
    "typescript": {"Int": "number", "Bool": "boolean", "Text": "string"},
    "rust": {"Int": "i64", "Bool": "bool", "Text": "String"},
}


def type_text(lang: str, t: Type) -> str:
    args = [type_text(lang, a) for a in t.args]
    match lang, t.name:
        case "python", "List":
            return f"list[{args[0]}]"
        case "python", "Option":
            return f"{args[0]} | None"
        case "python", "Result":
            return f"Result[{', '.join(args)}]"
        case "typescript", "List":
            return f"{args[0]}[]" if re.fullmatch(r"[\w\[\]]+", args[0]) else f"Array<{args[0]}>"
        case "typescript", "Option":
            return f"{args[0]} | null"
        case "rust", "List":
            return f"Vec<{args[0]}>"
    name = TYPE_NAMES[lang].get(t.name, t.name)
    return f"{name}<{', '.join(args)}>" if args else name


PYTHON_RESULT = """\
@dataclass(frozen=True)
class Ok[T]:
    value: T


@dataclass(frozen=True)
class Err[E]:
    error: E


type Result[T, E] = Ok[T] | Err[E]"""

TS_RESULT = "type Result<T, E> = { ok: true; value: T } | { ok: false; error: E };"

RUST_DERIVE = "#[derive(Debug, Clone, PartialEq)]"


def decl_text(lang: str, d: Decl) -> str:
    def ty(t: Type) -> str:
        return type_text(lang, t)

    match lang:
        case "tato":
            if d.fields:
                return f"type {d.name} = {{ {', '.join(f'{n}: {ty(t)}' for n, t in d.fields)} }}"
            cases = [f"{v}({', '.join(ty(t) for _, t in p)})" if p else v for v, p in d.variants]
            return f"type {d.name} = {' | '.join(cases)}"
        case "python":

            def cls(name: str, fields: tuple[tuple[str, Type], ...]) -> str:
                # Quoted, so a recursive type can name itself before it exists.
                body = [f"    {n}: {json.dumps(ty(t)) if uses(t, d.name) else ty(t)}" for n, t in fields] or ["    pass"]
                return "\n".join(["@dataclass(frozen=True)", f"class {name}:", *body])

            if d.fields:
                return cls(d.name, d.fields)
            return "\n\n\n".join([*(cls(v, p) for v, p in d.variants), f"type {d.name} = {' | '.join(v for v, _ in d.variants)}"])
        case "typescript":
            if d.fields:
                return "\n".join([f"type {d.name} = {{", *(f"  {camel(n)}: {ty(t)};" for n, t in d.fields), "};"])
            cases = [f"  | {{ {'; '.join([f'kind: {json.dumps(v)}', *(f'{camel(n)}: {ty(t)}' for n, t in p)])} }}" for v, p in d.variants]
            return "\n".join([f"type {d.name} =", *cases]) + ";"
        case "rust":
            if d.fields:
                return "\n".join([RUST_DERIVE, f"pub struct {d.name} {{", *(f"    pub {n}: {ty(t)}," for n, t in d.fields), "}"])

            def payload(t: Type) -> str:
                return f"Box<{ty(t)}>" if t.name == d.name else ty(t)

            cases = [f"    {v}({', '.join(payload(t) for _, t in p)})," if p else f"    {v}," for v, p in d.variants]
            return "\n".join([RUST_DERIVE, f"pub enum {d.name} {{", *cases, "}"])
    raise ValueError(lang)


def fn_text(lang: str, f: Fn) -> str:
    """The signature alone, the way the language would write it."""
    params = ", ".join(f"{camel(n) if lang == 'typescript' else n}: {type_text(lang, t)}" for n, t in f.params)
    ret = type_text(lang, f.ret)
    return {
        "tato": f"fn {f.name}({params}) -> {ret}",
        "python": f"def {f.name}({params}) -> {ret}: ...",
        "typescript": f"function {camel(f.name)}({params}): {ret}",
        "rust": f"pub fn {f.name}({params}) -> {ret}",
    }[lang]


def types_text(lang: str, api: Interface) -> str:
    """The type declarations, exactly as a solution file has to contain them."""
    decls = [decl_text(lang, d) for d in api.decls]
    if lang == "python":
        head = ["from dataclasses import dataclass"] if decls or api.has_result() else []
        parts = [*head, *([PYTHON_RESULT] if api.has_result() else []), *decls]
        return "\n\n\n".join(parts)
    if lang == "typescript" and api.has_result():
        decls = [TS_RESULT, *decls]
    return "\n\n".join(decls)


def value_text(lang: str, v: object, api: Interface) -> str:
    def go(x: object) -> str:
        return value_text(lang, x, api)

    match v:
        case bool():
            return str(v) if lang == "python" else str(v).lower()
        case int():
            return str(v)
        case str():
            return f"{json.dumps(v)}.to_string()" if lang == "rust" else json.dumps(v)
        case list():
            return f"{'vec!' if lang == 'rust' else ''}[{', '.join(map(go, v))}]"
        case CallExpr(name, args):
            return f"{camel(name) if lang == 'typescript' else name}({', '.join(map(go, args))})"
        case Rec(name, fields):
            match lang:
                case "python":
                    return f"{name}({', '.join(f'{n}={go(x)}' for n, x in fields)})"
                case "typescript":
                    return f"{{ {', '.join(f'{camel(n)}: {go(x)}' for n, x in fields)} }}"
            return f"{name} {{ {', '.join(f'{n}: {go(x)}' for n, x in fields)} }}"
        case Ctor("Some", (x,)) if lang in ("python", "typescript"):
            return go(x)
        case Ctor("None", ()) if lang == "typescript":
            return "null"
        case Ctor("Ok", (x,)) if lang == "typescript":
            return f"{{ ok: true, value: {go(x)} }}"
        case Ctor("Err", (x,)) if lang == "typescript":
            return f"{{ ok: false, error: {go(x)} }}"
        case Ctor("Some" | "None" | "Ok" | "Err", args):
            return f"{v.name}({', '.join(map(go, args))})" if args else v.name
        case Ctor(name, args):
            owner, payload = api.variants[name]
            if len(args) != len(payload):
                raise NotationError(f"{name} takes {len(payload)} value(s), got {len(args)}")
            match lang:
                case "python":
                    return f"{name}({', '.join(map(go, args))})"
                case "typescript":
                    return f"{{ {', '.join([f'kind: {json.dumps(name)}', *(f'{camel(n)}: {go(x)}' for (n, _), x in zip(payload, args, strict=True))])} }}"
                case "rust":
                    inner = [f"Box::new({go(x)})" if t.name == owner else go(x) for (_, t), x in zip(payload, args, strict=True)]
                    return f"{owner}::{name}({', '.join(inner)})" if inner else f"{owner}::{name}"
            return f"{name}({', '.join(map(go, args))})" if args else name
    raise NotationError(f"cannot render {v!r}")


TS_SAME = """\
function same(a: unknown, b: unknown): boolean {
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return a === b;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const [x, y] = [a as Record<string, unknown>, b as Record<string, unknown>];
  const keys = Object.keys(x);
  return keys.length === Object.keys(y).length && keys.every((k) => k in y && same(x[k], y[k]));
}"""


def driver_text(lang: str, api: Interface, cases: list[tuple[CallExpr, object]]) -> str:
    """A main that prints `true` or `false` per hidden case, then `end`."""
    lines = []
    for call, want in cases:
        got, expected = value_text(lang, call, api), value_text(lang, want, api)
        ret = type_text(lang, api.fn(call.name).ret)
        match lang:
            case "tato":
                lines.append(f"  io.print({got} == {expected});")
            case "python":
                lines.append(f'    print("true" if {got} == {expected} else "false", flush=True)')
            case "typescript":
                lines.append(f"console.log(same({got}, {expected}));")
            case "rust":
                # The annotation is what lets `vec![]` and `Ok(1)` infer.
                lines.append(f'    {{ let want: {ret} = {expected}; println!("{{}}", {got} == want); }}')
    body = "\n".join(lines)
    return {
        "tato": f'fn main() -> Unit uses {{io}} {{\n{body}\n  io.print("end")\n}}\n',
        "python": f'if __name__ == "__main__":\n{body}\n    print("end")\n',
        "typescript": f'{TS_SAME}\n{body}\nconsole.log("end");\n',
        "rust": f'fn main() {{\n{body}\n    println!("end");\n}}\n',
    }[lang]
