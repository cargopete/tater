import tempfile
import unittest
from pathlib import Path

from tatobench import tokens
from tatobench.toolchains import EXT, LANGS


class Pieces(unittest.TestCase):
    def test_words_numbers_punctuation_and_whitespace_are_pieces(self) -> None:
        self.assertEqual(tokens.pieces(""), 0)
        self.assertEqual(tokens.pieces("fn add"), 2)  # "fn", " add"
        self.assertEqual(tokens.pieces("x = 1234"), 4)  # "x", " =", " 123", "4"
        self.assertEqual(tokens.pieces("a\n    b"), 4)  # "a", "\n", "   ", " b"

    def test_counters_always_include_pieces(self) -> None:
        self.assertIn("pieces", tokens.counters())


class Measure(unittest.TestCase):
    def test_every_language_is_counted_for_every_task(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            for name, size in (("a", 1), ("b", 3)):
                (root / name).mkdir()
                (root / name / "task.toml").write_text("")
                for lang in LANGS:
                    (root / name / f"solution.{EXT[lang]}").write_text("x " * size if lang == "tato" else "x y z w " * size)
            rows = tokens.measure(root, {"pieces": tokens.pieces})
        self.assertEqual([r.task for r in rows], ["a", "b"])
        self.assertEqual(tokens.cheaper_tasks(rows, "pieces"), {"python": 2, "typescript": 2, "rust": 2})
        self.assertEqual(tokens.totals(rows, "pieces")["tato"], tokens.pieces("x ") + tokens.pieces("x " * 3))

    def test_costliest_names_the_most_frequent_pieces(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "a").mkdir()
            (root / "a" / "solution.tato").write_text("fn a() {\n  x\n  x\n}")
            top = dict(tokens.costliest(["a"], "tato", root))
        self.assertEqual(top["x"], 2)
        self.assertEqual(top["<newline+indent>"], 2)

    def test_the_real_corpus_is_counted(self) -> None:
        rows = tokens.measure(use={"pieces": tokens.pieces})
        self.assertGreaterEqual(len(rows), 40)
        self.assertTrue(all(n > 0 for r in rows for per in r.counts.values() for n in per.values()))
        self.assertIn("Tasks where tato is cheaper", tokens.render(rows))
