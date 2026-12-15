import tempfile
import unittest
from pathlib import Path

from tatobench.startup import chain

SLOW_ONCE = 'if [ ! -e "$0" ]; then touch "$0"; sleep 0.3; fi; echo hello'


class Chain(unittest.TestCase):
    def setUp(self) -> None:
        holder = tempfile.TemporaryDirectory()
        self.addCleanup(holder.cleanup)
        self.slow_once = ["sh", "-c", SLOW_ONCE, str(Path(holder.name) / "seen")]

    def test_every_command_is_charged(self) -> None:
        r = chain([["sleep", "0.1"], ["sh", "-c", "sleep 0.1; echo last"]])
        self.assertGreater(r.wall_ns, 200_000_000)
        self.assertEqual(r.stdout, "last\n")

    def test_a_first_launch_is_charged_unless_it_is_paid_for(self) -> None:
        self.assertGreater(chain([["true"], self.slow_once]).wall_ns, 300_000_000)

    def test_a_launch_before_the_measurement_is_free(self) -> None:
        r = chain([["true"], self.slow_once], launched_before=True)
        self.assertLess(r.wall_ns, 300_000_000)
        self.assertEqual(r.stdout, "hello\n")
