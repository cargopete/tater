import hashlib
import unittest

from tatobench import corpus
from tatobench.toolchains import LANGS


class Corpus(unittest.TestCase):
    def test_same_size_in_means_same_bytes_out(self) -> None:
        for lang in LANGS:
            with self.subTest(lang):
                a, b = (hashlib.sha256(corpus.generate(lang, 40).encode()).hexdigest() for _ in range(2))
                self.assertEqual(a, b)

    def test_grows_in_proportion_to_units(self) -> None:
        for lang in LANGS:
            with self.subTest(lang):
                small, large = (corpus.count_lines(corpus.generate(lang, n)) for n in (160, 320))
                self.assertAlmostEqual(large / small, 2, delta=0.02)

    def test_every_unit_is_reached_from_main(self) -> None:
        text = corpus.generate("tato", 40)
        for i in range(40):
            self.assertEqual(text.count(f"unit_{i}("), 2, "defined once and called once")

    def test_blank_lines_do_not_count(self) -> None:
        self.assertEqual(corpus.count_lines("a\n\n  \nb\n"), 2)
