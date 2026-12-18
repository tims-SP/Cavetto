"""Window geometry and keyboard targeting in the UI Kit acceptance suite."""
from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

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

    def test_restore_reads_the_moving_content_not_the_scroll_border(self):
        # A -665 request moved the content only 500 logical points. The
        # scroll control itself stayed at y=144 throughout the operation.
        panel = "showcase-base-panel"
        before = {"y": -352}
        bounds = Mock(return_value=before)
        scroll = Mock(return_value={"y": 148})
        suite.restore_panel_scroll(panel, 148, bounds, scroll)
        bounds.assert_called_once_with(panel)
        scroll.assert_called_once_with(501, panel, before)

    def test_incomplete_scroll_restoration_blocks_panel_change(self):
        with self.assertRaises(AssertionError):
            suite.restore_panel_scroll("panel", 148, lambda _: {"y": -352}, lambda *_: {"y": 80})


class KeyboardTest(unittest.TestCase):
    def check_script(self, platform, key, shell, steps, timeout):
        with patch.object(suite.sys, "platform", platform), patch.object(suite.subprocess, "check_call") as call:
            suite.os_key(key, 28269, {})
        call.assert_called_once()
        cmd = call.call_args.args[0]
        self.assertEqual(cmd[0], shell)
        self.assertEqual(call.call_args.kwargs["timeout"], timeout)
        script = cmd[-1]
        pos = 0
        for step in steps:
            pos = script.index(step, pos) + len(step)

    def test_macos_activates_and_rechecks_owner_before_key(self):
        self.check_script("darwin", "Escape", "osascript", [
            "whose unix id is 28269", "set frontmost of hostProcess to true",
            "repeat 50 times", "delay 0.1", "end repeat",
            "whose frontmost is true", "if activePid is not 28269 then error", "key code 53",
        ], 12)

    def test_windows_activates_and_rechecks_owner_before_key(self):
        self.check_script("win32", "Tab", "powershell", [
            "Get-Process -Id 28269", "ElapsedMilliseconds -lt 5000", "$target.MainWindowHandle",
            "SetForegroundWindow($window)", "$owner = [ActiveWindow]::Owner()",
            "if ($owner -ne 28269) { throw", "SendWait('{TAB}')",
        ], 30)

    def test_focus_or_permission_error_stops_without_fallback(self):
        for platform in ("darwin", "win32"):
            with patch.object(suite.sys, "platform", platform), patch.object(suite.subprocess, "check_call") as call:
                call.side_effect = suite.subprocess.CalledProcessError(1, "activation failed")
                with self.assertRaises(suite.subprocess.CalledProcessError):
                    suite.os_key("Escape", 28269, {})
                call.assert_called_once()

    def test_invalid_target_does_not_send_keys(self):
        with patch.object(suite.subprocess, "check_call") as call:
            with self.assertRaises(ValueError):
                suite.os_key("Tab", 0, {})
            with self.assertRaises(ValueError):
                suite.os_key("Delete", 28269, {})
            call.assert_not_called()
