"""Geometry regressions for short desktop windows in the UI Kit acceptance suite."""
from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path
import unittest

spec = spec_from_file_location("uikit_suite", Path(__file__).resolve().parents[1] / "e2e/run-uikit-cli-suite.py")
suite = module_from_spec(spec)
spec.loader.exec_module(suite)


class ViewportTest(unittest.TestCase):
    # 1280x768 desktop. GPUI reports logical coordinates even on Retina hosts.
    viewport = {"x":14, "y":144, "width":1252, "height":580, "scaleFactor":2}
    slider = {"x":224, "y":1080, "width":34, "height":38}

    def test_reveal_clipped_button_and_accept_scroll_limit(self):
        self.assertEqual(suite.scroll_to_reveal(self.viewport, self.slider), -665)
        # The Host clamps movement at the bottom of content.
        self.assertEqual(suite.scroll_to_reveal(self.viewport, dict(self.slider, y=580)), 0)

    def test_detect_top_and_bottom_clipping(self):
        self.assertGreater(suite.scroll_to_reveal(self.viewport, dict(self.slider, y=80)), 0)
        self.assertGreater(suite.scroll_to_reveal(self.viewport, dict(self.slider, y=125)), 0)
        self.assertEqual(suite.scroll_to_reveal(self.viewport, dict(self.slider, y=144)), 0)
        # Center at y=723, one point above the status bar on 768px desktops.
        self.assertLess(suite.scroll_to_reveal(self.viewport, dict(self.slider, y=704)), 0)
        self.assertLess(suite.scroll_to_reveal(self.viewport, dict(self.slider, y=705)), 0)
        self.assertEqual(suite.scroll_to_reveal(dict(self.viewport, height=1412), self.slider), 0)

    def test_vertical_scroll_cannot_fix_horizontal_clipping(self):
        with self.assertRaisesRegex(AssertionError, "horizontal"):
            suite.scroll_to_reveal(self.viewport, dict(self.slider, x=1260))
