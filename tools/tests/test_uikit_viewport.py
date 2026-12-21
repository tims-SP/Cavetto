"""Window geometry and keyboard targeting in the UI Kit acceptance suite."""
from importlib import import_module
import unittest
from unittest.mock import Mock, patch

from PIL import Image

from tools.e2e import uikit_viewport as geometry

suite = import_module("tools.e2e.run-uikit-cli-suite")


class ViewportTest(unittest.TestCase):
    # 1280x768 desktop. Rune reports logical coordinates even on Retina hosts.
    viewport = {"x":14, "y":144, "width":1252, "height":580, "scaleFactor":2}
    slider = {"x":224, "y":1080, "width":34, "height":38}

    def test_expired_wheel_receipt_never_exposes_the_rpc_payload(self):
        step = dict(ok=True, method="host.input")
        batch = dict(allOk=True, executedSteps=1, receipts=[step])
        suite.check_wheel_receipt(batch)
        for code in ("HOST_ACTION_RESULT_UNKNOWN", "secret"):
            failed = dict(step, ok=False, error=dict(code=code, message="secret"), summary="secret")
            with self.assertRaises(RuntimeError) as error:
                suite.check_wheel_receipt(dict(batch, receipts=[failed]))
            self.assertNotIn("secret", str(error.exception))
        for malformed in (dict(batch, executedSteps=0), dict(batch, receipts=[step, step]),
                          dict(batch, receipts=[dict(step, method="framework.invoke")])):
            with self.assertRaises(RuntimeError):
                suite.check_wheel_receipt(malformed)

    def test_picker_must_update_the_calendar_across_a_year_boundary(self):
        ids = ["calendar-day-8", "datepicker", "datepicker-calendar-next", "datepicker-calendar-day-9",
               "bottomtabbar-feed", "topbar-back", "open-actionsheet-btn", "actionsheet-profile",
               "open-bottomsheet-btn", "bottomsheet-close"]
        actions = [{"routedPublicId": "showcase-" + name} for name in ids]
        tabs = ["feed", "home", "profile"]
        def receipt(day):
            return {"day": day, "selected": True, "trigger": "Pick a date " + day}
        first = receipt("2026-12-08")
        second = receipt("2027-01-09")
        geometry.verify_selections(actions, [first, second], tabs)
        alternate = dict(receipt("2026-12-07"), before="2026-12-08")
        alternate_actions = [{"routedPublicId": "showcase-calendar-day-7"}, *actions[1:]]
        geometry.verify_selections(alternate_actions, [alternate, second], tabs)
        for invalid in (dict(first, before=first["day"]), dict(alternate, before="2026-12-09"),
                        dict(alternate, before="2026-11-08"), receipt("2026-12-07")):
            with self.subTest(invalid=invalid), self.assertRaises(AssertionError):
                route = actions if invalid["day"] == first["day"] else alternate_actions
                geometry.verify_selections(route, [invalid, second], tabs)
        with self.assertRaisesRegex(AssertionError, "action sequence"):
            geometry.verify_selections(actions, [alternate, second], tabs)
        for invalid in (receipt("2026-12-09"), receipt("2027-02-09"), receipt("2027-01-08"),
                        dict(second, trigger=first["trigger"]), dict(second, selected=False)):
            with self.subTest(invalid=invalid), self.assertRaises(AssertionError):
                geometry.verify_selections(actions, [first, invalid], tabs)
        with self.assertRaisesRegex(AssertionError, "navigate"):
            geometry.verify_selections(actions, [first, second], ["feed", "feed", "profile"])
        with self.assertRaisesRegex(AssertionError, "action sequence"):
            geometry.verify_selections(actions[:-1], [first, second], tabs)

    def test_reveal_clipped_button_and_accept_scroll_limit(self):
        self.assertEqual(geometry.scroll_to_reveal(self.viewport, self.slider), -665)
        # The Host clamps movement at the bottom of content.
        self.assertEqual(geometry.scroll_to_reveal(self.viewport, dict(self.slider, y=580)), 0)

    def test_detect_top_and_bottom_clipping(self):
        self.assertGreater(geometry.scroll_to_reveal(self.viewport, dict(self.slider, y=80)), 0)
        self.assertGreater(geometry.scroll_to_reveal(self.viewport, dict(self.slider, y=125)), 0)
        self.assertEqual(geometry.scroll_to_reveal(self.viewport, dict(self.slider, y=144)), 0)
        # Center at y=723, one point above the status bar on 768px desktops.
        self.assertLess(geometry.scroll_to_reveal(self.viewport, dict(self.slider, y=704)), 0)
        self.assertLess(geometry.scroll_to_reveal(self.viewport, dict(self.slider, y=705)), 0)
        self.assertEqual(geometry.scroll_to_reveal(dict(self.viewport, height=1412), self.slider), 0)

    def test_vertical_scroll_cannot_fix_horizontal_clipping(self):
        with self.assertRaisesRegex(AssertionError, "horizontal"):
            geometry.scroll_to_reveal(self.viewport, dict(self.slider, x=1260))

    def test_restore_reads_the_moving_content_not_the_scroll_border(self):
        # A -665 request moved the content only 500 logical points. The
        # scroll control itself stayed at y=144 throughout the operation.
        panel = "showcase-base-panel"
        before = {"y": -352}
        bounds = Mock(return_value=before)
        scroll = Mock(return_value={"y": 148})
        geometry.restore_panel_scroll(panel, 148, bounds, scroll)
        bounds.assert_called_once_with(panel)
        scroll.assert_called_once_with(501, panel, before)

    def test_incomplete_scroll_restoration_blocks_panel_change(self):
        with self.assertRaises(AssertionError):
            geometry.restore_panel_scroll("panel", 148, lambda _: {"y": -352}, lambda *_: {"y": 80})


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


class PaintedBodyTest(unittest.TestCase):
    viewport = {"x": 12, "y": 24, "width": 176, "height": 100}
    top = {"x": 30, "y": 32, "width": 50, "height": 18}
    lower = {"x": 30, "y": 105, "width": 50, "height": 18}

    def test_visible_controls_are_measured_when_the_clip_reveals_them(self):
        first = {"showcase-top": self.top, "showcase-next": None}
        second = {"showcase-top": None, "showcase-next": self.lower}
        scan = Mock(side_effect=[first, second, second, first])
        wheel = Mock()
        body = geometry.Body(self.viewport, scan, wheel)
        body.inspect(list(first))
        self.assertEqual(body.coverage, {"showcase-top": self.top, "showcase-next": self.lower})
        body.restore()
        self.assertEqual([call.args for call in wheel.call_args_list], [([13, 74], -60), ([13, 74], 61)])
        self.assertEqual([entry["id"] for entry in body.scrolls], ["showcase-next", "showcase-top"])
        self.assertEqual(body.distance, 0)

    def test_missing_or_duplicate_ids_and_stale_movement_are_rejected(self):
        with self.assertRaisesRegex(AssertionError, "Ambiguous"):
            geometry.visible_bounds({"id": "root", "children": [{"id": "repeat"}, {"id": "repeat"}]})
        with self.assertRaisesRegex(AssertionError, "Missing UI Kit"):
            geometry.Body(self.viewport, lambda: {}, Mock()).inspect(["missing"])
        before = {"showcase-top": self.top}
        with patch.object(geometry.time, "monotonic", side_effect=(0, 11)):
            with self.assertRaisesRegex(AssertionError, "No visible content moved"):
                geometry.Body(self.viewport, lambda: before, Mock()).turn(before, -100)
        self.assertIsNone(geometry.changed_control(before, {"showcase-top": self.lower}, -25))

    def test_hidden_anchor_must_return_after_scroll(self):
        before = {"showcase-top": self.top, "next": None}
        lower = {"showcase-top": None, "next": self.lower}
        failed = {"showcase-top": dict(self.top, y=36), "next": None}
        scan = Mock(side_effect=[before, lower, lower, failed])
        body = geometry.Body(self.viewport, scan, Mock())
        body.inspect(list(before))
        with self.assertRaisesRegex(AssertionError, "Failed to restore"):
            body.restore()

    def test_action_rejects_collapsed_nonfinite_and_external_rects(self):
        for rect in (dict(self.top, height=0), dict(self.top, width=float("nan")),
                     dict(self.top, y=True), dict(self.top, x=600), dict(self.top, y=140)):
            body = geometry.Body(self.viewport, lambda: {"control": rect}, Mock())
            with self.subTest(rect=rect), self.assertRaises(AssertionError):
                body.inspect(["control"], action=True)
            self.assertFalse(body.coverage)

    def test_separator_checks_ink_span_color_and_thickness_at_both_scales(self):
        separator = dict(self.top, x=28, y=60, height=1, width=144)
        for scale in (1, 2):
            image = Image.new("RGB", (200 * scale, 140 * scale), "#272926")
            image.paste("#444741", (28 * scale, 60 * scale, 172 * scale, 61 * scale))
            measured = geometry.separator_pixels(image, self.viewport, separator)
            self.assertEqual((measured["height"], measured["width"]), (scale, 144 * scale))
            for rect, color in (((100, 60, 101, 61), "#444744"), ((27, 60, 28, 61), "#444741"),
                                ((28, 61, 172, 62), "#444741"), ((28, 60, 172, 61), "#272926")):
                damaged = image.copy()
                damaged.paste(color, tuple(n * scale for n in rect))
                with self.assertRaises(AssertionError):
                    geometry.separator_pixels(damaged, self.viewport, separator)


class CanvasTest(unittest.TestCase):
    viewport = {"x": 12, "y": 20, "width": 396, "height": 280}
    chart = {"x": 28, "y": 40, "width": 364, "height": 160}
    vector = {"x": 28, "y": 40, "width": 360, "height": 90}

    def test_reveal_requires_the_entire_canvas_and_restores_the_panel(self):
        before = {"showcase-top": dict(self.chart, height=40), "canvas": dict(self.chart, y=240, height=60)}
        after = {"showcase-top": None, "canvas": self.chart}
        body = geometry.Body(self.viewport, Mock(side_effect=[before, after, after, before]), Mock())
        self.assertEqual(body.reveal("canvas", 160), self.chart)
        body.restore()
        self.assertEqual(body.distance, 0)
        self.assertEqual(len(body.scrolls), 2)

    def test_scroll_evidence_cannot_reuse_hidden_controls_or_stationary_frames(self):
        names = (*geometry.BASE_CONTROLS, *geometry.DATA_CONTROLS, *geometry.DEVICE_CONTROLS, "p0-vector-canvas")
        controls = dict.fromkeys(names, self.chart)
        event = {"point": [13, 160], "dy": -46, "before": dict(self.chart, y=86),
                 "after": self.chart, "id": "showcase-chart"}
        geometry.verify_controls(controls, self.viewport, [event])
        with self.assertRaisesRegex(AssertionError, "displacement"):
            geometry.verify_controls(controls, self.viewport, [dict(event, before=self.chart)])
        with self.assertRaisesRegex(AssertionError, "outside"):
            geometry.verify_controls({**controls, "showcase-chart": dict(self.chart, y=420)}, self.viewport, [])
        controls.pop("showcase-select")
        with self.assertRaisesRegex(AssertionError, "Unobserved"):
            geometry.verify_controls(controls, self.viewport, [])

    def test_bar_height_color_rounding_and_gaps_are_checked(self):
        from PIL import ImageDraw
        for scale in (1, 2):
            image = Image.new("RGB", (420 * scale, 340 * scale), "#272926")
            draw = ImageDraw.Draw(image)
            for x, h in zip((40, 78, 116, 154, 192), (28, 64, 48, 88, 72)):
                draw.rounded_rectangle((x * scale, (170 - h) * scale,
                                        (x + 26) * scale - 1, 170 * scale - 1),
                                       radius=4 * scale, fill="#829d89")
            self.assertEqual(geometry.chart_pixels(image, self.viewport, self.chart)["bars"][1], [66, 129])
            for rect, color in (((116, 120, 142, 137), "#ffffff"),
                                ((78, 106, 83, 113), "#829d89"), ((68, 152, 72, 157), "#829d89")):
                damaged = image.copy()
                damaged.paste(color, tuple(n * scale for n in rect))
                with self.assertRaises(AssertionError):
                    geometry.chart_pixels(damaged, self.viewport, self.chart)

    def test_vector_requires_glyphs_and_every_bezier_segment(self):
        from PIL import ImageDraw
        image = Image.new("RGB", (420, 340), "#272926")
        canvas = Image.new("RGB", (360, 90), "#1b1c1a")
        draw = ImageDraw.Draw(canvas)
        draw.line((18, 68, 340, 68), fill="#444741", width=2)
        for x, y in ((48, 40), (230, 50), (260, 52), (298, 37), (332, 24)):
            draw.line((x - 2, y, x + 2, y), fill="#829d89", width=2)
        image.paste(canvas, (28, 40))
        with self.assertRaisesRegex(AssertionError, "text"):
            geometry.vector_pixels(image, self.viewport, self.vector)
        draw.text((66, 44), "Quadratic path", fill="#f4f1ea")
        image.paste(canvas, (28, 40))
        self.assertEqual(geometry.vector_pixels(image, self.viewport, self.vector)["curve_samples"], 5)
        overlap = image.copy()
        ImageDraw.Draw(overlap).text((70, 58), "Over the line", fill="#f4f1ea")
        with self.assertRaisesRegex(AssertionError, "over the curve"):
            geometry.vector_pixels(overlap, self.viewport, self.vector)
        image.paste("#1b1c1a", (254, 86, 266, 96))
        with self.assertRaisesRegex(AssertionError, "curve"):
            geometry.vector_pixels(image, self.viewport, self.vector)
