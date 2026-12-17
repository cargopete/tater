"""The size report counts source bytes, not Unicode code points."""

import tempfile
import unittest
from pathlib import Path

from sizes import sizes


class SizesTest(unittest.TestCase):
    def test_bytes_and_nonblank_lines(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            task = root / "example"
            task.mkdir()
            for extension in ("tato", "py", "ts", "rs"):
                (task / f"solution.{extension}").write_text("é\n  \nvalue\n")
            self.assertEqual(set(sizes(root).values()), {(12, 2)})

    def test_missing_language_is_not_zero(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(ValueError):
                sizes(Path(directory))


if __name__ == "__main__":
    unittest.main()
