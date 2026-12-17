import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from tatobench import authoring
from tatobench.toolchains import LANGS, Tools

TOOLS = Tools.find()
TASKS = {t.name: t for t in authoring.load_tasks()}


class Scratch(unittest.TestCase):
    def setUp(self) -> None:
        # Inside the bench directory, so node sees its package.json and treats the files as modules.
        (authoring.ROOT / "out").mkdir(exist_ok=True)
        holder = tempfile.TemporaryDirectory(dir=authoring.ROOT / "out")
        self.addCleanup(holder.cleanup)
        self.out = Path(holder.name)


class Tasks(Scratch):
    def test_the_suite_is_big_enough_and_every_task_has_several_cases(self) -> None:
        self.assertGreaterEqual(sum(t.tier == "core" for t in TASKS.values()), 30)
        self.assertGreaterEqual(sum(t.tier == "hard" for t in TASKS.values()), 10)
        for t in TASKS.values():
            with self.subTest(t.name):
                self.assertGreaterEqual(len(t.cases), 5)
                called = {name for call, _ in t.cases for name in [call.name]}
                self.assertEqual(called, {f.name for f in t.api.fns}, "every function is tested")

    def test_references_pass_in_every_language(self) -> None:
        self.assertEqual(authoring.check_references(TOOLS, list(TASKS.values()), LANGS, self.out), [])

    def test_prompts_never_show_the_cases(self) -> None:
        for t in TASKS.values():
            for lang in LANGS:
                with self.subTest(task=t.name, lang=lang):
                    prompt = authoring.prompt_for(t, lang)
                    self.assertNotIn(authoring.driver_text(lang, t.api, t.cases), prompt)
                    self.assertEqual("# tato in one page" in prompt, lang == "tato")

    def test_typescript_prompts_use_typescript_names(self) -> None:
        prompt = authoring.prompt_for(TASKS["bank_transfer"], "typescript")
        self.assertIn("a missing `fromId`", prompt)
        self.assertNotIn("from_id", prompt)

    def test_the_language_guide_is_true(self) -> None:
        guide = authoring.code_from(authoring.PRIMER.read_text())
        self.assertIn("fn favourites(", guide)
        claims = """
fn paren_operand(a: Int, b: Int) -> Int { 1 + (if a > b { a } else { b }) }
fn inner_block() -> Int { { let a = 1; let b: Int = a + 1; a * b } }
test "claims in the guide" {
  assert(paren_operand(1, 2) == 3);
  assert(inner_block() == 2);
  assert(list.get([1], -1) == None);
  assert(0 - 7 / 2 == -3 && -7 / 2 == -3);
  assert([Stars(1)] == [Stars(1)]);
  assert(17 - 17 / 5 * 5 == 2)
}
"""
        path = self.out / "guide.tato"
        path.write_text(guide + claims)
        self.assertEqual(authoring.call([TOOLS.tato, "test", path])[0], 0)
        for wrong in (
            "fn f(list: List<Int>) -> Option<Int> { list.get(list, 0) }",
            "fn f(a: Int) -> Int { 1 + if a > 1 { a } else { 1 } }",
            "fn f(a: Int,) -> Int { a }",
        ):
            with self.subTest(wrong):
                path.write_text(wrong)
                self.assertEqual(authoring.call([TOOLS.tato, "check", path])[0], 1)


class Judge(Scratch):
    def judge(self, lang: str, code: str) -> authoring.Verdict:
        return authoring.judge(TOOLS, TASKS["discount"], lang, code, self.out / lang)

    def test_a_type_error_does_not_compile(self) -> None:
        wrong = {
            "tato": "fn discounted(cents: Int, percent: Int) -> Int { true }",
            "python": 'def discounted(cents: int, percent: int) -> int:\n    return "free"',
            "typescript": 'function discounted(cents: number, percent: number): number { return "free"; }',
            "rust": "pub fn discounted(cents: i64, percent: i64) -> i64 { true }",
        }
        named = {"tato": "E0201", "python": "Incompatible return value", "typescript": "TS2322", "rust": "E0308"}
        for lang, code in wrong.items():
            with self.subTest(lang):
                v = self.judge(lang, code)
                self.assertEqual((v.compiled, v.passed), (False, False))
                self.assertIn(named[lang], v.error or "")

    def test_a_wrong_answer_compiles_and_fails(self) -> None:
        wrong = {
            "tato": "fn discounted(cents: Int, percent: Int) -> Int { cents - cents * percent / 100 }",
            "python": "def discounted(cents: int, percent: int) -> int:\n    return cents - cents * percent // 100",
            "typescript": "function discounted(cents: number, percent: number): number { return cents - Math.floor((cents * percent) / 100); }",
            "rust": "pub fn discounted(cents: i64, percent: i64) -> i64 { cents - cents * percent / 100 }",
        }
        for lang, code in wrong.items():
            with self.subTest(lang):
                v = self.judge(lang, code)
                self.assertEqual((v.compiled, v.passed, v.cases_passed), (True, False, 5), "only the two clamping cases fail")

    def test_a_crash_keeps_the_cases_before_it(self) -> None:
        v = self.judge("rust", "pub fn discounted(cents: i64, percent: i64) -> i64 { if cents == 500 { panic!() } cents - cents * percent / 100 }")
        self.assertEqual((v.compiled, v.passed, v.cases_passed), (True, False, 2))

    def test_an_endless_program_is_stopped(self) -> None:
        with mock.patch.object(authoring, "TIMEOUT_S", 2):
            v = self.judge("python", "def discounted(cents: int, percent: int) -> int:\n    while True:\n        pass")
        self.assertEqual((v.compiled, v.passed), (True, False))
        self.assertIn("timed out", v.error or "")


class Scoring(Scratch):
    def test_tiers_are_scored_apart(self) -> None:
        def sample(name: str, code: str) -> authoring.Sample:
            prompt = authoring.digest(authoring.prompt_for(TASKS[name], "python"))
            return authoring.Sample(name, "python", "stub", "2026-01-01", prompt, code, 100, 20, 5)

        samples = [sample("discount", "def discounted(cents: int) -> str:\n    return 1"), sample("life", authoring.reference(TASKS["life"], "python"))]
        scored = authoring.score(TOOLS, [TASKS["discount"], TASKS["life"]], samples, self.out)
        rows = [(r["tier"], r["lang"], r["compiled"]["k"], r["passed"]["k"], r["passed"]["n"]) for r in scored["rows"]]
        self.assertEqual(rows, [("core", "python", 0, 0, 1), ("hard", "python", 1, 1, 1)])
        self.assertEqual(scored["stale_prompts"], 0)

        (both,) = authoring.pooled([scored, scored])
        self.assertEqual((both["lang"], both["compiled"]["k"], both["compiled"]["n"]), ("python", 2, 4))

    def test_a_changed_prompt_is_noticed(self) -> None:
        old = authoring.Sample("discount", "python", "stub", "2026-01-01", "0" * 16, "x: int = 1", None, None, None)
        scored = authoring.score(TOOLS, [TASKS["discount"]], [old], self.out)
        self.assertEqual(scored["stale_prompts"], 1)


class Replies(unittest.TestCase):
    def test_takes_the_longest_fenced_block(self) -> None:
        self.assertEqual(authoring.code_from("Sure:\n```rust\nfn a() {}\nfn b() {}\n```\nor\n```\nx\n```\n"), "fn a() {}\nfn b() {}\n")
        self.assertEqual(authoring.code_from("fn a() {}"), "fn a() {}")

    def test_reads_plain_text_and_json(self) -> None:
        self.assertEqual(authoring.parse_output("hello"), ("hello", {"input_tokens": None, "output_tokens": None, "thinking_tokens": None}))
        usage = {
            "input_tokens": 2,
            "cache_creation_input_tokens": 600,
            "cache_read_input_tokens": 40,
            "output_tokens": 9,
            "output_tokens_details": {"thinking_tokens": 4},
        }
        reply, counted = authoring.parse_output(json.dumps({"result": "x", "usage": usage}))
        self.assertEqual((reply, counted), ("x", {"input_tokens": 642, "output_tokens": 9, "thinking_tokens": 4}))

    def test_an_error_is_not_a_reply(self) -> None:
        with self.assertRaisesRegex(RuntimeError, "limit reached"):
            authoring.parse_output(json.dumps({"is_error": True, "result": "limit reached"}))


class Recording(unittest.TestCase):
    def setUp(self) -> None:
        holder = tempfile.TemporaryDirectory()
        self.addCleanup(holder.cleanup)
        self.home = Path(holder.name)
        patch = mock.patch.object(authoring, "SAMPLES", self.home)
        patch.start()
        self.addCleanup(patch.stop)

    def record(self, script: str, langs: tuple[str, ...] = ("tato", "rust")) -> list[str]:
        said: list[str] = []
        authoring.record("stub", [sys.executable, "-c", script], [TASKS["discount"]], langs, 2, said.append)
        return said

    def test_records_once_and_resumes(self) -> None:
        self.record("import sys; print('```\\n' + sys.stdin.read().splitlines()[0] + '\\n```')")
        samples = authoring.load_samples(self.home / "stub.jsonl")
        self.assertEqual([(s.task, s.lang, s.model) for s in samples], [("discount", "tato", "stub"), ("discount", "rust", "stub")])
        self.assertIn("Write a Rust module", samples[1].reply)
        self.assertEqual(self.record("raise SystemExit(1)")[0], "0 to record")

    def test_the_mock_model_needs_no_command_and_passes_every_gate(self) -> None:
        langs = ("tato", "python", "typescript", "rust")
        path = authoring.record("mock", None, [TASKS["discount"]], langs, 2, lambda _: None, self.home)
        samples = authoring.load_samples(path)
        self.assertEqual({s.lang for s in samples}, set(langs))
        with tempfile.TemporaryDirectory() as out:
            result = authoring.score(TOOLS, [TASKS["discount"]], samples, Path(out))
        self.assertEqual(result["model"], "mock")
        self.assertEqual(authoring.code_from(samples[0].reply).strip(), authoring.reference(TASKS["discount"], samples[0].lang).strip())

    def test_a_failed_call_leaves_a_gap_and_not_a_failed_program(self) -> None:
        with self.assertRaisesRegex(RuntimeError, "2 calls failed"):
            self.record("raise SystemExit(1)")
        self.assertFalse((self.home / "stub.jsonl").exists())

    def test_the_model_runs_in_an_empty_directory(self) -> None:
        self.record("import os; print(os.listdir('.'))", ("rust",))
        self.assertEqual(authoring.load_samples(self.home / "stub.jsonl")[0].reply.strip(), "[]")


class Statistics(unittest.TestCase):
    def test_wilson_interval(self) -> None:
        low, high = authoring.wilson(30, 30)
        self.assertAlmostEqual(low, 0.886, places=3)
        self.assertAlmostEqual(high, 1.0, places=6)
        low, high = authoring.wilson(15, 30)
        self.assertAlmostEqual((low + high) / 2, 0.5, places=6)
