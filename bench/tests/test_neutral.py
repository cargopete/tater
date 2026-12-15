import unittest

from tatobench.neutral import (
    CallExpr,
    Ctor,
    Interface,
    NotationError,
    driver_text,
    fn_text,
    parse_decl,
    parse_fn,
    parse_value,
    type_text,
    types_text,
    value_text,
)
from tatobench.toolchains import LANGS

API = Interface(
    [
        parse_decl("Line = { name: Text, unit_cents: Int }"),
        parse_decl("Coupon = NoCoupon | PercentOff(percent: Int)"),
        parse_decl("Expr = Num(value: Int) | Add(left: Expr, right: Expr)"),
    ],
    [parse_fn("line_total(lines: List<Line>, coupon: Coupon) -> Result<Int, Text>"), parse_fn("find_it(rows: List<List<Int>>) -> Option<Int>")],
)


def in_all(render) -> dict[str, str]:
    return {lang: render(lang) for lang in LANGS}


class Notation(unittest.TestCase):
    def test_values(self) -> None:
        self.assertEqual(parse_value("-3"), -3)
        self.assertEqual(parse_value('["a", "b\\n"]'), ["a", "b\n"])
        self.assertEqual(parse_value("Some(true)"), Ctor("Some", (True,)))
        self.assertEqual(parse_value("put([], 2)"), CallExpr("put", ([], 2)))

    def test_rejects_what_it_cannot_read(self) -> None:
        for text in ("", "1 2", "[1", "Line { name }", "@"):
            with self.subTest(text), self.assertRaises(NotationError):
                parse_value(text)

    def test_variant_names_must_be_unique(self) -> None:
        with self.assertRaises(NotationError):
            Interface([parse_decl("A = X | Y"), parse_decl("B = Y | Z")], [])

    def test_payload_count_is_checked(self) -> None:
        with self.assertRaises(NotationError):
            value_text("rust", parse_value("PercentOff(1, 2)"), API)


class Rendering(unittest.TestCase):
    def test_types(self) -> None:
        self.assertEqual(
            in_all(lambda lang: type_text(lang, API.fn("find_it").params[0][1])),
            {"tato": "List<List<Int>>", "python": "list[list[int]]", "typescript": "number[][]", "rust": "Vec<Vec<i64>>"},
        )
        maybe = parse_fn("f(x: List<Option<Int>>) -> Int").params[0][1]
        self.assertEqual(type_text("typescript", maybe), "Array<number | null>")

    def test_signatures(self) -> None:
        self.assertEqual(
            in_all(lambda lang: fn_text(lang, API.fn("line_total"))),
            {
                "tato": "fn line_total(lines: List<Line>, coupon: Coupon) -> Result<Int, Text>",
                "python": "def line_total(lines: list[Line], coupon: Coupon) -> Result[int, str]: ...",
                "typescript": "function lineTotal(lines: Line[], coupon: Coupon): Result<number, string>",
                "rust": "pub fn line_total(lines: Vec<Line>, coupon: Coupon) -> Result<i64, String>",
            },
        )

    def test_values(self) -> None:
        value = parse_value('[Line { name: "tea", unit_cents: 250 }]')
        self.assertEqual(
            in_all(lambda lang: value_text(lang, value, API)),
            {
                "tato": '[Line { name: "tea", unit_cents: 250 }]',
                "python": '[Line(name="tea", unit_cents=250)]',
                "typescript": '[{ name: "tea", unitCents: 250 }]',
                "rust": 'vec![Line { name: "tea".to_string(), unit_cents: 250 }]',
            },
        )
        self.assertEqual(
            in_all(lambda lang: value_text(lang, parse_value("Err(PercentOff(5))"), API)),
            {
                "tato": "Err(PercentOff(5))",
                "python": "Err(PercentOff(5))",
                "typescript": '{ ok: false, error: { kind: "PercentOff", percent: 5 } }',
                "rust": "Err(Coupon::PercentOff(5))",
            },
        )

    def test_recursive_types_are_boxed_in_rust_only(self) -> None:
        self.assertIn("Add(Box<Expr>, Box<Expr>)", types_text("rust", API))
        self.assertEqual(value_text("rust", parse_value("Add(Num(1), Num(2))"), API), "Expr::Add(Box::new(Expr::Num(1)), Box::new(Expr::Num(2)))")
        self.assertIn("Add(Expr, Expr)", types_text("tato", API))

    def test_driver_asks_every_case_once(self) -> None:
        call = parse_value("find_it([[1], []])")
        assert isinstance(call, CallExpr)
        for lang, text in in_all(lambda lang: driver_text(lang, API, [(call, parse_value("None"))] * 3)).items():
            with self.subTest(lang):
                self.assertEqual(text.count("findIt(" if lang == "typescript" else "find_it("), 3)
