import subprocess
import sys
import time
import unittest
from unittest import mock

from tatobench import host

SPIN = "import time; end = time.monotonic() + 1.5\nwhile time.monotonic() < end: pass"


class Neighbours(unittest.TestCase):
    def test_own_work_is_subtracted_and_counters_may_wrap(self) -> None:
        # 2 s on the clock, 4 s of CPU on the machine, 1 s of it mine.
        with mock.patch.object(host.Neighbours, "read", side_effect=[(0.0, 2**32 - 100, 1.0), (2.0, 300, 2.0)]), mock.patch("os.sysconf", return_value=100):
            self.assertEqual(host.Neighbours().cores(), 1.5)

    def test_sees_a_busy_stranger(self) -> None:
        before = host.Neighbours()
        with subprocess.Popen([sys.executable, "-c", SPIN]) as stranger:
            time.sleep(1.4)
            # Until it has been waited for, its CPU time is not counted as mine.
            self.assertGreater(before.cores(), 0.5)
            stranger.wait()


class Undisturbed(unittest.TestCase):
    def run_with(self, cores: list[float], limit: float | None) -> tuple[tuple[int, float], list[str]]:
        runs, said = iter(range(1, 10)), []
        with mock.patch.object(host.Neighbours, "cores", side_effect=cores), mock.patch("time.sleep"):
            return host.undisturbed(lambda: next(runs), limit, said.append), said

    def test_waits_for_calm_and_repeats_a_disturbed_run(self) -> None:
        wait, calm = [0.1, 5.0, 0.1, 0.1, 0.1], [0.1, 0.1, 0.1]
        (run, cores), said = self.run_with([*wait, 3.0, *calm, 0.2], limit=1)
        self.assertEqual((run, cores), (2, 0.2))
        self.assertEqual([line.split(":")[0] for line in said], ["waiting", "disturbed"])

    def test_without_a_limit_it_runs_once_and_still_says_what_it_saw(self) -> None:
        self.assertEqual(self.run_with([7.0], limit=None), ((1, 7.0), []))
