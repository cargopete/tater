import sys
import unittest
from unittest import mock

from tatobench import measure
from tatobench.measure import CommandFailed, Run, round_robin, run, run_ok, spread


class Measure(unittest.TestCase):
    def test_reports_output_exit_code_and_cost(self) -> None:
        r = run(["sh", "-c", "echo out; echo err >&2; exit 3"])
        self.assertEqual((r.stdout, r.stderr, r.code), ("out\n", "err\n", 3))
        self.assertGreater(r.wall_ns, 0)

    def test_peak_memory_is_the_childs_own_or_nothing(self) -> None:
        # Allocated and written to. The harness itself is far smaller, on Linux too.
        big = [sys.executable, "-c", "b'x' * 300_000_000"]
        self.assertGreater(run_ok(big).rss_bytes or 0, 300_000_000)
        with mock.patch.object(measure, "MACOS", False):
            self.assertGreater(run_ok(big).rss_bytes or 0, 300_000_000)
            self.assertIsNone(run_ok(["true"]).rss_bytes, "smaller than the harness, so it cannot be seen")

    def test_hidden_memory_is_left_out_of_the_table(self) -> None:
        seen, hidden = Run(1, 1, 2_000_000, 0, "", ""), Run(1, 1, None, 0, "", "")
        self.assertEqual((measure.summarise([seen])["rss_mb"] or {})["median"], 2)
        self.assertIsNone(measure.summarise([seen, hidden])["rss_mb"])

    def test_cpu_time_is_the_childs_own(self) -> None:
        busy = run_ok(["sh", "-c", "i=0; while [ $i -lt 200000 ]; do i=$((i+1)); done"])
        idle = run_ok(["sleep", "0.2"])
        self.assertGreater(busy.cpu_ns, 5 * idle.cpu_ns)
        self.assertGreater(idle.wall_ns, 200_000_000)

    def test_a_failed_command_is_never_a_measurement(self) -> None:
        with self.assertRaisesRegex(CommandFailed, "exit 7"):
            run_ok(["sh", "-c", "exit 7"])

    def test_spread(self) -> None:
        self.assertEqual(spread([4, 1, 3, 2, 5]), {"n": 5, "median": 3, "min": 1, "q1": 2, "q3": 4})
        self.assertEqual(spread([7])["q3"], 7)
        with self.assertRaises(ValueError):
            spread([])

    def test_round_robin_interleaves_and_drops_the_warmup(self) -> None:
        order = []

        def job(name: str):
            def go() -> Run:
                order.append(name)
                return Run(len(order), 0, 0, 0, "", "")

            return go

        got = round_robin({"a": job("a"), "b": job("b")}, runs=2, warmup=1)
        self.assertEqual("".join(order), "ababab")
        self.assertEqual([r.wall_ns for r in got["a"]], [3, 5])
