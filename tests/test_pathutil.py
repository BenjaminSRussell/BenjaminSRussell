"""Tests for scripts/pathutil.display_path, including a path on another drive (Windows)."""
from __future__ import annotations

import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "scripts"))

from pathutil import display_path  # noqa: E402

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))


class DisplayPathTests(unittest.TestCase):
    def test_relative_when_on_the_same_drive(self):
        target = os.path.join(ROOT, "assets", "v9", "x.svg")
        self.assertEqual(display_path(target, ROOT), os.path.join("assets", "v9", "x.svg"))

    def test_other_drive_falls_back_to_absolute(self):
        # A temp dir on another drive than the repo (repo on E:, temp on D: here). No other drive: skip.
        temp = os.path.abspath(tempfile.gettempdir())
        if os.path.splitdrive(temp)[0].lower() == os.path.splitdrive(ROOT)[0].lower():
            self.skipTest("needs a temp dir on a different drive than the repo")
        target = os.path.join(temp, "stats.json")
        self.assertEqual(display_path(target, ROOT), os.path.abspath(target))


if __name__ == "__main__":
    unittest.main()
