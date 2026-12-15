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
        reads = [({}, 0.0, 2**32 - 100, 1.0), ({}, 2.0, 300, 2.0)]
        with mock.patch.object(host.Neighbours, "read", side_effect=reads), mock.patch("os.sysconf", return_value=100):
            self.assertEqual(host.Neighbours().load(), host.Load(1.5, None))

    def test_gpu_time_is_counted_client_by_client(self) -> None:
        def listing(**spent: int) -> str:
            client = '+-o AGXDeviceUserClient  <class AGXDeviceUserClient, id {}, active>\n  "AppUsage" = ({{"API"="Metal","accumulatedGPUTime"={}}})\n'
            return "".join(client.format(who, ns) for who, ns in spent.items())

        # One goes on, one exits after a lifetime of work, one is new: 0.5 s and 0.3 s of work in 2 s.
        before, after = listing(a=10**9, b=9 * 10**12), listing(a=15 * 10**8, c=3 * 10**8)
        with mock.patch.object(host, "ask", side_effect=[before, after]), mock.patch("sys.platform", "darwin"):
            first, second = host.gpu_time(), host.gpu_time()
        with mock.patch.object(host.Neighbours, "read", side_effect=[(first, 0.0, 0, 0.0), (second, 2.0, 0, 0.0)]):
            self.assertEqual(host.Neighbours().load(), host.Load(0.0, 0.4))

    def test_sees_a_busy_stranger(self) -> None:
        before = host.Neighbours()
        with subprocess.Popen([sys.executable, "-c", SPIN]) as stranger:
            time.sleep(1.4)
            # Until it has been waited for, its CPU time is not counted as mine.
            self.assertGreater(before.load().cores, 0.5)
            stranger.wait()


class Undisturbed(unittest.TestCase):
    def run_with(self, loads: list[host.Load], limit: float | None) -> tuple[tuple[int, host.Load], list[str]]:
        runs, said = iter(range(1, 10)), []
        with mock.patch.object(host.Neighbours, "load", side_effect=loads), mock.patch("time.sleep"):
            return host.undisturbed(lambda: next(runs), limit, said.append), said

    def test_waits_for_calm_and_repeats_a_disturbed_run(self) -> None:
        calm, quiet = host.Load(0.1, 0.06), host.Load(0.2, 0.06)
        # A model server on the GPU disturbs as much as a compiler on the cores.
        for noise in (host.Load(5.0, 0.06), host.Load(0.1, 0.97)):
            with self.subTest(str(noise)):
                result, said = self.run_with([calm, noise, calm, calm, calm, noise, calm, calm, calm, quiet], limit=1)
                self.assertEqual(result, (2, quiet))
                self.assertEqual(said, [f"waiting: something else is using {noise}", f"disturbed: something else used {noise}; once more"])

    def test_a_system_that_does_not_tell_about_its_gpu_can_still_be_calm(self) -> None:
        self.assertTrue(host.Load(0.1, None).calm(1))

    def test_without_a_limit_it_runs_once_and_still_says_what_it_saw(self) -> None:
        busy = host.Load(7.0, 0.9)
        self.assertEqual(self.run_with([busy], limit=None), ((1, busy), []))
