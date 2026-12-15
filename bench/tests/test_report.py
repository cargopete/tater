import json
import re
import unittest

from tatobench import authoring, host, report, spawn
from tatobench.measure import run_ok
from tatobench.toolchains import Tools

RESULTS = sorted((host.ROOT / "results").glob("*.json"))


class Numbers(unittest.TestCase):
    def test_significant_digits(self) -> None:
        self.assertEqual([report.sig(x) for x in (0, 0.2514, 1.2345, 78.96, 143.6, 100022, 21146)], ["0", "0.251", "1.23", "79.0", "144", "100,000", "21,100"])
        self.assertEqual([report.big(x) for x in (950, 15_700, 1_266_000)], ["950", "15.7k", "1.27M"])
        self.assertEqual([report.size(x) for x in (257, 1_088, 16_700_000, None)], ["257 bytes", "1.09 KB", "16.7 MB", "n/a"])

    def test_durations_pick_their_unit(self) -> None:
        self.assertEqual(report.duration({"median": 194, "q1": 190, "q3": 200}), "194 ns (190–200)")
        self.assertEqual(report.duration({"median": 26_500, "q1": 26_000, "q3": 27_000}), "26.5 µs (26.0–27.0)")
        self.assertEqual(report.duration({"median": 1_140_000, "q1": 1_130_000, "q3": 1_150_000}), "1.14 ms (1.13–1.15)")


class Committed(unittest.TestCase):
    def test_tables_are_rendered_from_the_committed_json(self) -> None:
        self.assertTrue(RESULTS)
        for path in RESULTS:
            with self.subTest(path.name):
                self.assertEqual(path.with_suffix(".md").read_text(), report.render(json.loads(path.read_text())))

    def test_the_readme_quotes_the_latest_results(self) -> None:
        latest = RESULTS[-1].with_suffix(".md")
        section = (host.ROOT.parent / "README.md").read_text().split("\n## Benchmarks\n")[1].split("\n## ")[0]
        self.assertIn(f"bench/results/{latest.name}", section)
        self.assertIn(f"results/{latest.name}", (host.ROOT / "README.md").read_text())
        quoted = re.findall(r"[\d,.]+ ms|\d+/\d+", section)
        self.assertEqual(len(quoted), 12)
        for cell in quoted:
            self.assertIn(f" {cell} ", latest.read_text())

    def test_nothing_personal_is_committed(self) -> None:
        for path in [*RESULTS, *authoring.SAMPLES.glob("*.jsonl")]:
            with self.subTest(path.name):
                text = path.read_text()
                self.assertIsNone(re.search(r"/Users/|/home/|[\w.+-]+@[\w-]+\.\w+", text))


class Tots(unittest.TestCase):
    def test_the_empty_row_is_backed_by_the_compiler(self) -> None:
        probe = spawn.probe_tots(Tools.find())
        self.assertTrue(probe["parses"] or str(probe["evidence"]).startswith("E0"))


class Programs(unittest.TestCase):
    def test_the_timed_programs_pass_their_own_checkers(self) -> None:
        tools = Tools.find()
        for lang, name in (("python", "spawn.py"), ("typescript", "spawn.ts")):
            with self.subTest(name):
                run_ok(tools.check(lang, spawn.PROGRAMS / name, host.ROOT / "out", node_types=True))
