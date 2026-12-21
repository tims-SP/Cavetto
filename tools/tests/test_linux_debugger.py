"""Measure debugger recovery from the two captured RGB frames without a running host."""

from importlib import import_module
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

from PIL import Image

TOOLS = Path(__file__).resolve().parents[1]
with patch.object(sys, "path", [str(TOOLS / "e2e"), *sys.path]):
    debugger = import_module("run-linux-debugger")


class ThemeChange(unittest.TestCase):
    def test_ignore_local_damage_and_low_contrast_and_reject_changed_geometry(self):
        before = Image.new("RGB", (100, 80))
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "after.png"
            after = before.copy()
            after.paste("white", (0, 0, 50, 40))
            after.save(path)
            self.assertIsNone(debugger.theme_change(before, path))
            after.paste("white", (50, 0, 51, 1))
            after.save(path)
            self.assertEqual(debugger.theme_change(before, path), 2001)
            Image.new("RGB", before.size, (31, 31, 31)).save(path)
            self.assertIsNone(debugger.theme_change(before, path))
            Image.new("RGB", (80, 100), "white").save(path)
            with self.assertRaisesRegex(AssertionError, "resized"):
                debugger.theme_change(before, path)

    def test_retained_lease_recovery(self):
        root = TOOLS.parent / "docs/evidence/rune-linux-2026-12-19/debugger"
        report = json.loads((root / "summary.json").read_bytes())
        self.assertEqual(report["frames"], {f: debugger.sha256(root / f)
                                           for f in ("before.png", "after.png")})
        with Image.open(root / "before.png") as original:
            count = debugger.theme_change(original.convert("RGB"), root / "after.png")
        self.assertIsNotNone(count)
        self.assertEqual(count, report["changed_pixels"])
        self.assertGreaterEqual(report["observed_s"], report["lease_s"])
        self.assertGreater(report["after"], report["before"])
        self.assertNotEqual(report["old_generation"], report["new_generation"])
        self.assertEqual(report["scope"]["stepped"], "step_over")
        self.assertEqual(report["exit"], 0)
