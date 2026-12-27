"""The preview scale gate needs both browser configuration and device pixels."""
import importlib
import importlib.util
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from PIL import Image


HAS_PLAYWRIGHT = importlib.util.find_spec("playwright") is not None
if HAS_PLAYWRIGHT:
    e2e = Path(__file__).resolve().parents[1] / "e2e"
    with patch.object(sys, "path", [str(e2e), *sys.path]):
        runner = importlib.import_module("run-web-rendering")


@unittest.skipUnless(HAS_PLAYWRIGHT, "Web acceptance requires Playwright")
class PreviewScaleTests(unittest.TestCase):
    def test_only_firefox_with_explicit_scale_gets_a_profile_preference(self):
        for engine in ("chromium", "firefox", "webkit"):
            for scale in (None, 1, 2):
                with self.subTest(engine=engine, scale=scale):
                    args = SimpleNamespace(browser=engine, hud_targets=scale, executable="/test/browser")
                    pw = Mock()
                    runner.launch_browser(pw, args)
                    expected = {"executable_path": args.executable}
                    if engine == "firefox" and scale:
                        expected["firefox_user_prefs"] = {"layout.css.devPixelsPerPx": f"{scale}.0"}
                    getattr(pw, engine).launch.assert_called_once_with(**expected)

    def sample(self, ratio, pixels, contrast=5):
        page = Mock()
        page.evaluate.return_value = ratio
        target = page.get_by_label.return_value
        target.bounding_box.return_value = {"width": 136.25, "height": 23.5}
        target.screenshot.side_effect = lambda *, path, scale: Image.new("RGB", pixels).save(path)
        with TemporaryDirectory() as root, patch.object(runner, "field_contrast", return_value=contrast):
            args = SimpleNamespace(out=Path(root), hud_targets=2)
            return runner.target_sample(page, args, {}, "initial")

    def test_css_capture_cannot_replace_device_pixels_even_if_ratio_is_correct(self):
        for ratio, size in ((1, (136, 23)), (2, (136, 47)), (2, (273, 23)), (2, (136, 23))):
            with self.subTest(size=size), self.assertRaises(AssertionError):
                self.sample(ratio, size)

    def test_fractional_edges_are_rounded_without_waiving_contrast(self):
        self.assertEqual(self.sample(2, (273, 47))["pixels"], [273, 47])
        with self.assertRaisesRegex(AssertionError, "contrast"):
            self.sample(2, (273, 47), contrast=4.49)
