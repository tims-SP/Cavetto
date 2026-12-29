"""Guard the Linux GUI test's acceptance criteria independently of a running desktop."""

import importlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, Mock, patch

from PIL import Image, ImageDraw

DRIVERS = Path(__file__).resolve().parents[1] / "e2e"
with patch.object(sys, "path", [str(DRIVERS), *sys.path]):
    import manager_compact as compact
    import manager_publisher as publisher
    import manager_repair as recovery
    import manager_title as title
    import manager_x11 as x11
    manager = importlib.import_module("run-linux-manager")
    if sys.platform == "linux":
        registry_window = importlib.import_module("run-linux-registry")


@unittest.skipUnless(sys.platform == "linux", "Uses an isolated Linux registry process")
class RegistryWindowTest(unittest.TestCase):
    def test_suspended_service_resumes_even_after_a_failed_ui_assertion(self):
        with subprocess.Popen([sys.executable, "-c", "import signal; signal.pause()"]) as child:
            try:
                with self.assertRaisesRegex(AssertionError, "test failure"):
                    with registry_window.suspended(child):
                        state = Path(f"/proc/{child.pid}/status").read_text()
                        self.assertIn("State:\tT", state)
                        raise AssertionError("test failure")
                child.terminate()
                child.wait(timeout=5)
            finally:
                if child.poll() is None:
                    child.kill()

    def test_newest_first_needs_one_distinct_visible_row_per_version(self):
        driver = Mock()
        check = registry_window.Recipient.order
        for rows in ([(10, 20)], [(9, 21), (10, 26)], [(9, 21), (10, 21)],
                     [(10, 18), (9, 30), (10, 44)], [(10, 18), (9, 30), (1, 44)]):
            positions = {}
            for version, y in rows:
                positions.setdefault(x11.words(f"Choose v{version}"), []).append((10, y))
            driver.screen.positions = positions
            with self.assertRaises(AssertionError):
                check(driver, [10, 9])
        driver.record.assert_not_called()
        driver.screen.positions = {"choose v 10": [(11, 30)], "choose v 9": [(11, 42)]}
        check(driver, [10, 9])
        driver.record.assert_called_once_with("visible-order", versions=[10, 9])

    def test_restarting_a_listener_cannot_switch_to_a_network_address(self):
        distribution = registry_window.registry.Distribution
        self.assertEqual(registry_window.registry.endpoint("http://127.0.0.1:65535"), "127.0.0.1:65535")
        for url in ("http://0.0.0.0:9980", "http://127.0.0.1:9980/", "https://example.test:9980",
                    "127.0.0.1:9980", "http://127.0.0.1:0", "http://127.0.0.1:65536", None):
            with self.assertRaisesRegex(AssertionError, "endpoint"):
                with distribution.serving(SimpleNamespace(url=url, server=Path(".")), same_address=True):
                    self.fail("Unexpected listener")


class ManagerScreenTest(unittest.TestCase):
    def test_shared_window_driver_never_writes_private_failure_details(self):
        failure = subprocess.CalledProcessError(9, ["operator", "/private/key.pk8", "cvdesk1_record"])
        with tempfile.TemporaryDirectory() as work:
            out = Path(work) / "result"
            args = ["driver", "--desktop", "host", "--dev-home", "kit", "--sdk", "sdk",
                    "--out", str(out)]
            with patch.object(sys, "argv", args), patch.dict(sys.modules, {"manager_x11": x11}), \
                 patch.object(x11, "portal_services"), self.assertRaises(SystemExit) as exit_status:
                publisher.window_check("Independent GUI", Mock(side_effect=failure))
            summary = (out / "summary.json").read_text()
            self.assertEqual(json.loads(summary)["events"],
                             [{"event": "failure", "kind": "CalledProcessError"}])
            for term in ("/private", "cvdesk1_", ".pk8", work):
                self.assertNotIn(term, summary + str(exit_status.exception))

    @staticmethod
    def title_frame(widths, *, review=True):
        image = Image.new("RGB", (240, 64), "#121214")
        draw = ImageDraw.Draw(image)
        if review:
            draw.rectangle((7, 10, 93, 18), fill="#14dbb8")
        x = 89
        for width in widths:
            if width >= 13:
                draw.line((x + width // 2, 38, x + width // 2, 56), fill="white", width=2)
                draw.line((x, 46, x + width - 1, 46), fill="white", width=2)
            else:
                draw.rectangle((x, 38, x + width - 1, 56), outline="white")
            x += 20 if width >= 13 else 13
        return image

    def test_two_full_width_glyphs_and_signature_heading_are_required(self):
        self.assertTrue(title.readable(self.title_frame([18, 19])))
        self.assertFalse(title.readable(self.title_frame([18, 19], review=False)))
        for widths in ([], [18], [7, 7], [7, 19], [18, 7], [38]):
            frame = self.title_frame(widths)
            self.assertTrue(title.visible(frame))
            self.assertEqual(title.glyphs(frame), widths)
            self.assertFalse(title.readable(frame), widths)

    def test_even_a_transient_missing_glyph_fails_after_a_correct_repaint(self):
        files = self.title_frame([], review=False)
        good = self.title_frame([18, 19])
        bad = self.title_frame([7, 7])
        for first, middle, invalid_time in ((bad, good, 0), (good, bad, 490), (good, good, None)):
            sample = Mock(side_effect=[files, files, first, middle, good])
            with (patch.object(title.time, "monotonic", side_effect=[0, .005, .010, .500, 4.020]),
                  patch.object(title.time, "sleep"), patch("builtins.print")):
                initial, last, failure, report = title.observe(sample)
            self.assertIs(initial, first)
            self.assertIs(last, good)
            self.assertIs(failure, None if invalid_time is None else bad)
            self.assertEqual(report["invalid_at_ms"], invalid_time)
            self.assertEqual(report["first_gap_ms"], 5)
            self.assertEqual(report["frames"], 3)
            self.assertGreaterEqual(report["span_ms"], 4000)

    def test_failed_title_still_records_evidence_before_trust(self):
        with tempfile.TemporaryDirectory() as work:
            driver = Mock(files=Path(work))
            driver.screen.image.size = (820, 680)
            with patch.object(manager, "watch", return_value={"invalid_at_ms": 0}):
                with self.assertRaisesRegex(AssertionError, "missing or unreadable"):
                    manager.Manager.verify_title(driver, "download", 1)
            self.assertEqual([call.args[0] for call in driver.save.call_args_list],
                             ["download-title-first", "download-title-last", "download-title-invalid"])
            driver.record.assert_called_once_with("title-rendering", version=1, invalid_at_ms=0)
            driver.click.assert_not_called()

    def test_narrow_window_keeps_wide_destructive_actions_but_ignores_backgrounds(self):
        image = Image.new("L", (320, 568), 11)
        draw = ImageDraw.Draw(image)
        draw.rounded_rectangle((24, 24, 295, 374), radius=12, fill=53)
        draw.rectangle((0, 388, 319, 425), fill=48)
        draw.rounded_rectangle((24, 482, 206, 519), radius=9, fill=51)
        draw.rounded_rectangle((24, 528, 214, 565), radius=9, fill=72)
        self.assertEqual(x11.manager_buttons(image), [(24, 482, 207, 520), (24, 528, 215, 566)])

    def test_missing_portal_has_setup_guidance(self):
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaisesRegex(AssertionError, "xdg-desktop-portal-gtk.*--portal-prefix"):
                x11.portal_services(Path(root))

    def test_cancel_locator_reads_action_rows_and_maps_back_to_the_client(self):
        image = Image.new("RGB", (900, 580), "white")
        ImageDraw.Draw(image).rectangle((0, 84, 899, 495), fill="black")
        for attempts, expected in (([(84, 66)], (42, 33)), ([None, None, (900, 68)], (450, 530)),
                                   ([None] * 4, None)):
            with patch.object(x11, "text_point", side_effect=attempts) as locate:
                self.assertEqual(x11._cancel_button(image, {}), expected)
                for call in locate.call_args_list:
                    self.assertEqual(call.args[0].convert("L").getextrema(), (255, 255))
                    self.assertEqual(call.args[1], "Cancel")

    def test_explicit_cancel_requires_focus_and_cannot_select_a_path(self):
        window = Mock(wid="owner")
        with self.assertRaisesRegex(AssertionError, "both cancel and select"):
            x11.choose(window, "Select", Path("file"), cancel_button=True)
        window.command.assert_not_called()
        window.command.side_effect = ["dialog", "Select access", "dialog", "other"]
        image = io.BytesIO()
        Image.new("RGB", (500, 400)).save(image, format="PNG")
        with patch.object(x11.subprocess, "check_output", return_value=image.getvalue()), \
             patch.object(x11, "_cancel_button", return_value=(30, 42)):
            with self.assertRaisesRegex(AssertionError, "lost focus"):
                x11.choose(window, "Select", None, cancel_button=True)
        self.assertFalse(any("click" in call.args for call in window.command.call_args_list))

    def test_gtk_requires_stable_exact_selection_before_return(self):
        window = Mock(wid="owner", env={"DISPLAY": ":private"})
        path = Path("/private/Journal 1.cavetto")
        expected = str(path).encode()
        responses = [b"/private/Journal l.cavetto", b"/other/Journal 1.cavetto",
                     expected, b"", expected, expected]
        submitted = False

        def command(action, *args):
            nonlocal submitted
            if action == "getactivewindow":
                return "owner" if submitted else "picker"
            if action == "getwindowname":
                return "Select package"
            if action == "key" and args[-1] == "Return":
                self.assertFalse(submitted)
                self.assertFalse(responses)
                submitted = True

        def selection(args, **kwargs):
            self.assertEqual(args, ["xclip", "-selection", "primary", "-out"])
            self.assertIs(kwargs["env"], window.env)
            self.assertTrue(kwargs["capture_output"])
            return subprocess.CompletedProcess(args, 0, responses.pop(0))

        window.command.side_effect = command
        with patch.object(x11.shutil, "which", return_value="xclip"), \
                patch.object(x11.subprocess, "run", side_effect=selection):
            x11.choose(window, "Select", path)
        self.assertTrue(submitted)

    def test_short_version_is_rechecked_on_a_single_frame(self):
        with tempfile.TemporaryDirectory() as root:
            window = Mock()
            image = Image.new("RGB", (960, 680), "#222225")
            window.screenshot.side_effect = image.save
            screen = x11.Screen(Path(root) / "frame.png", {}, Mock())
            lines = ["Notebook release 71\nWrite a note\nNo saved note", "Notebook release 1"]
            with patch.object(x11, "ocr", side_effect=lines) as recognize:
                screen.read(window, "v1", note=True, conditions=("release 1", "Write a note", "No saved note"))
            window.screenshot.assert_called_once()
            self.assertEqual(recognize.call_args.args[2], 7)

    def test_shared_label_requires_a_unique_action_before_click(self):
        with tempfile.TemporaryDirectory() as root:
            window = Mock()
            window.screenshot.side_effect = Image.new("RGB", (820, 680)).save
            screen = x11.Screen(Path(root) / "frame.png", {}, Mock())
            first, second = (40, 237, 116, 275), (40, 383, 116, 421)
            with patch.object(x11, "manager_buttons", side_effect=[[first, second], [first, first]]), \
                 patch.object(x11, "ocr", return_value="Open"):
                screen.read(window, "both", buttons=("Open",))
                for label in ("Open", "Manage"):
                    with self.assertRaises(AssertionError):
                        screen.click(window, label)
                window.click.assert_not_called()
                screen.read(window, "one", buttons=("Open",))
                self.assertEqual(screen.click(window, "Open"), (78, 256))
                window.click.assert_called_once_with(78, 256)

    def test_card_selection_requires_one_exact_visible_id(self):
        screen = x11.Screen(None, {}, None)
        screen.image = Image.new("RGB", (820, 680))
        screen.positions = {"manage": [(164, 256), (164, 402)]}
        window = Mock()
        target = "org.example.notes"
        for rows in (("", ""), (target + ".alt", "org-example-notes"), (target, target)):
            with patch.object(x11, "ocr", side_effect=rows), self.assertRaises(AssertionError):
                screen.click(window, "Manage", app_id=target)
        window.click.assert_not_called()
        rows = ["org.example.journal · v1 · Enabled", target + " · v1 · Enabled"]
        with patch.object(x11, "ocr", side_effect=rows):
            screen.click(window, "Manage", app_id=target)
        window.click.assert_called_once_with(164, 402)

    def test_light_action_is_found_when_page_ocr_omits_the_label(self):
        with tempfile.TemporaryDirectory() as root:
            window = Mock()
            image = Image.new("RGB", (960, 170), "#0b0b0d")
            draw = ImageDraw.Draw(image)
            draw.rounded_rectangle((813, 61, 937, 88), radius=7, fill="#fafafa")
            draw.text((823, 68), "Manage packages", fill="black")
            window.screenshot.side_effect = image.save
            saved = Mock()
            screen = x11.Screen(Path(root) / "frame.png", {}, saved)
            with patch.object(x11, "ocr", side_effect=["", "Manage packages"]):
                point = screen.read(window, "manage", locate="Manage packages")
            self.assertEqual(point, (875, 75))
            saved.assert_called_once_with("manage", screen.path)

    def test_version_and_receipt_are_whole_words(self):
        self.assertTrue(x11.has_phrase("Notebook release1.", "release 1"))
        self.assertFalse(x11.has_phrase("Notebook release 10", "release 1"))
        self.assertFalse(x11.has_phrase("Unsaved locally", "saved locally"))
        self.assertFalse(x11.has_phrase("maple syrups", "maple syrup"))

    def test_digest_requires_every_digit_on_one_line(self):
        line = Image.new("L", (160, 12))
        expected = "0123456789abcdef" * 4
        with patch.object(x11, "ocr", return_value="") as recognize:
            grouped = " ".join(expected[i:i + 8] for i in range(0, 64, 8))
            recognize.return_value = grouped
            self.assertTrue(x11.matches_digest(line, expected, {}))
            recognize.assert_called_once()
            # A one-digit error must never be accepted, wherever it occurs.
            for index in range(64):
                wrong = expected[:index] + ("0" if expected[index] != "0" else "1") + expected[index + 1:]
                recognize.return_value = wrong
                self.assertFalse(x11.matches_digest(line, expected, {}), index)
            for value in (expected[:63], expected + "0", expected[:32] + "\n" + expected[32:],
                          expected + "\n" + expected, ""):
                recognize.return_value = value
                self.assertFalse(x11.matches_digest(line, expected, {}))
            with self.assertRaises(AssertionError):
                x11.matches_digest(line, expected[:-1], {})

    def test_first_complete_digest_cannot_be_replaced_by_a_later_guess(self):
        line = Image.new("L", (160, 12))
        expected = "0123456789abcdef" * 4
        changed = expected[:15] + "e" + expected[16:]
        with patch.object(x11, "ocr", side_effect=[changed, expected]) as read:
            self.assertFalse(x11.matches_digest(line, expected, {}))
            read.assert_called_once()

    def test_incomplete_wide_digest_retries_with_all_ink_and_no_blank_margin(self):
        line = Image.new("L", (240, 31))
        line.paste(255, (8, 9, 210, 22))
        expected = "0123456789abcdef" * 4
        for incomplete in (expected[:-1], expected + "0"):
            with self.subTest(length=len(incomplete)), \
                    patch.object(x11, "ocr", side_effect=[incomplete, expected]) as read:
                self.assertTrue(x11.matches_digest(line, expected, {}))
                self.assertEqual([call.args[0].size for call in read.call_args_list],
                                 [(480, 62), (606, 39)])

    def test_wide_digest_strict_grayscale_before_binary(self):
        row = Image.new("L", (240, 31), 16)
        row.paste(186, (8, 9, 210, 22))
        row.paste(101, (40, 11, 80, 20))
        # The midpoint rounds to 127 before inversion, yielding 128 instead of 127.
        legacy = Image.new("L", row.size, 255)
        legacy.paste(0, (8, 9, 210, 22))
        legacy.paste(127, (40, 11, 80, 20))
        strict = legacy.copy()
        strict.paste(128, (40, 11, 80, 20))
        binary = legacy.point(lambda value: 255 if value > 141 else 0)
        views = [(legacy, 2), (legacy.crop((8, 9, 210, 22)), 3), (legacy, 3),
                 (legacy, 4), (strict, 3), (binary, 2), (binary, 3)]
        expected = "0123456789abcdef" * 4
        swapped = expected[8:16] + expected[:8] + expected[16:]
        incomplete = [expected + "0", expected[:-1], expected + "0", expected + "0"]
        cases = [(expected[:32] + " " + expected[32:], True, 5),
                 ("1" + expected[1:], False, 5), (swapped, False, 5),
                 (expected[:-1], True, 7), (expected + "0", True, 7),
                 (expected.replace("6", "G"), True, 7), (expected.upper(), True, 7),
                 (expected[:32] + "\n" + expected[32:], True, 7)]
        for candidate, accepted, count in cases:
            readings = incomplete + [candidate, "", expected]
            with self.subTest(candidate=candidate), patch.object(x11, "ocr", side_effect=readings) as read:
                self.assertEqual(x11.matches_digest(row, expected, {}), accepted)
                self.assertEqual(read.call_count, count)
                for index, call in enumerate(read.call_args_list):
                    source, scale = views[index]
                    size = (source.width * scale, source.height * scale)
                    reference = source.resize(size, Image.Resampling.LANCZOS)
                    image, env, mode = call.args
                    self.assertEqual((image.mode, image.size, env, mode), ("L", size, {}, 7))
                    self.assertEqual(image.tobytes(), reference.tobytes())
                    whitelist = "0123456789abcdef" + ("" if index == 4 else "ILOilo|GS")
                    self.assertEqual(call.kwargs, {"options": ("-c", "tessedit_char_whitelist=" + whitelist)})

    def test_tightly_framed_shell_digest_keeps_the_complete_field(self):
        line = Image.new("L", (240, 20))
        line.paste(255, (5, 5, 210, 16))
        expected = "0123456789abcdef" * 4
        with patch.object(x11, "ocr", side_effect=[expected + "0", expected]) as read:
            self.assertTrue(x11.matches_digest(line, expected, {}))
            self.assertEqual([call.args[0].size for call in read.call_args_list],
                             [(720, 60), (960, 80)])

    def test_wide_review_uses_only_the_fingerprint_field(self):
        image = Image.new("L", (860, 660), 255)
        expected = "0123456789abcdef" * 4
        image.paste(0, (32, 198, 828, 229))
        with patch.object(x11, "matches_digest", return_value=False) as read:
            with self.assertRaisesRegex(AssertionError, "fingerprint"):
                x11.fingerprint(image, expected, {})
            field, actual, _ = read.call_args.args
            self.assertEqual(actual, expected)
            self.assertEqual(field.size, (796, 31))
            self.assertEqual(field.getextrema(), (0, 0))
            self.assertEqual(read.call_args.kwargs, {"wrapped": False})

    def test_non_hex_ocr_glyphs_only(self):
        line = Image.new("L", (160, 12))
        digest = "6ab5af53" * 8
        with patch.object(x11, "ocr", return_value="GabSafS3" * 8):
            self.assertTrue(x11.matches_digest(line, digest, {}))
            self.assertFalse(x11.matches_digest(line, digest.replace("b", "8"), {}))
        with patch.object(x11, "ocr", side_effect=["", "", digest]) as retries:
            self.assertTrue(x11.matches_digest(line, digest, {}))
            self.assertEqual(retries.call_count, 3)
        with patch.object(x11, "ocr", side_effect=["", "", "", digest]) as retries:
            self.assertTrue(x11.matches_digest(line, digest, {}))
            self.assertEqual(retries.call_count, 4)

    def test_compact_digest_uses_only_the_visible_field_and_complete_groups(self):
        image = Image.new("L", (320, 568))
        expected = "0123456789abcdef" * 4
        wrapped = f"{expected[:24]}\n{expected[24:48]}\n{expected[48:]}"
        with patch.object(x11, "ocr", return_value=wrapped) as recognize:
            x11.fingerprint(image, expected, {})
            self.assertEqual(recognize.call_args.args[2], 6)
            for invalid in (wrapped[:-1], wrapped[1:], wrapped[:-1] + "0", expected,
                            f"{expected[:25]}\n{expected[25:]}"):
                recognize.return_value = invalid
                with self.subTest(text=invalid), self.assertRaises(AssertionError):
                    x11.fingerprint(image, expected, {})

    def test_controls_follow_window_layout_and_ignore_card_borders(self):
        for top in (40, 122):
            image = Image.new("RGB", (520, 260), "#0b0b0d")
            draw = ImageDraw.Draw(image)
            draw.rounded_rectangle((10, 15, 509, 245), radius=8, fill="#151517", outline="#303034")
            for left, color in ((52, "#fafafa"), (208, "#29292d"), (323, "#5f2027")):
                draw.rounded_rectangle((left, top, left + 98, top + 37), radius=9, fill=color)
                draw.text((left + 16, top + 12), "Action", fill="black" if left == 52 else "white")
            draw.rounded_rectangle((100, top + 46, 150, top + 73), radius=7, fill="#29292d")
            detected = x11.manager_buttons(image)
            self.assertEqual(len(detected), 3)
            for left, bounds in zip((52, 208, 323), detected):
                self.assertEqual(bounds, (left, top, left + 99, top + 38))
            compact = x11.manager_buttons(image, min_width=42, height_range=(25, 34))
            self.assertEqual(compact, [(100, top + 46, 151, top + 74)])
            # A rounded compact action can have an extra pixel at the
            # center of each edge while its first long run is inset.
            for edge in (top + 45, top + 74):
                draw.line((118, edge, 132, edge), fill="#29292d")
            extended = x11.manager_buttons(image, min_width=42, height_range=(25, 34))
            self.assertEqual(extended, [(100, top + 45, 151, top + 75)])


class InstallationStateTest(unittest.TestCase):
    def test_desktop_gets_a_clean_login_environment_but_driver_keeps_its_tools(self):
        keys = ("HOME", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR",
                "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
                "XDG_CACHE_HOME", "WINIT_X11_SCALE_FACTOR")
        session = dict.fromkeys(keys, "test")
        raw = dict(session, PATH="/build/bin", LANG="bad", LD_LIBRARY_PATH="/build/lib",
                   LD_PRELOAD="helper", CAVETTO_DEV_HOME="/kit", CAVETTO_DEV_RUNTIME_TOKEN="secret",
                   RUNE_CPU_FIRST="only", VK_DRIVER_FILES="/dev/null", XDG_DATA_DIRS="/launcher")
        with tempfile.TemporaryDirectory() as root:
            files = Path(root)
            (files / "publisher.pub").write_bytes(b"public test fixture")
            receipt = dict(id="org.example.notes", version=1, publisher=manager.sha256(files / "publisher.pub"),
                           capabilities=["storage.app"])
            with patch.object(manager.Manager, "fetch", return_value=receipt):
                driver = manager.Manager(Mock(), files / "cavetto", files, raw, versions=(1,))
            self.assertEqual(driver.desktop_env, dict(session, PATH="/usr/bin:/bin", LANG="C.UTF-8"))
            self.assertEqual(driver.screen.env["PATH"], "/build/bin")
            self.assertEqual(driver.screen.env["LD_LIBRARY_PATH"], "/build/lib")
            process = MagicMock()
            process.__enter__.return_value.wait.return_value = 0
            with (patch.object(manager, "running", return_value=process) as launch,
                  patch.object(driver, "enter"), patch.object(manager, "app_child") as child):
                child.return_value.__enter__.return_value.command.return_value = "Manage apps"
                with driver.session():
                    self.assertEqual(launch.call_args.args[2], driver.desktop_env)
            self.assertNotIn("CAVETTO_DEV_RUNTIME_TOKEN", driver.desktop_env)

    def test_preselection_needs_no_chooser_service_and_is_separate_from_repair(self):
        with tempfile.TemporaryDirectory() as root:
            out = Path(root) / "evidence"
            arguments = ["test", "--dev-home", root, "--desktop", root, "--sdk", root,
                         "--out", str(out), "--compact"]
            with patch.object(manager, "portal_services") as portal, patch.object(manager, "run") as run:
                for flag in ("--repair", "--oversized"):
                    with patch.object(sys, "argv", arguments + [flag]), patch.object(sys, "stderr", io.StringIO()):
                        with self.subTest(flag=flag), self.assertRaises(SystemExit):
                            manager.main()
                    self.assertFalse(out.exists())
                with patch.object(sys, "argv", arguments):
                    manager.main()
                self.assertTrue(run.call_args.args[0].compact)
                run.assert_called_once()
                portal.assert_not_called()

    def test_purge_requires_a_separate_confirmation_after_cancel(self):
        driver = Mock()
        compact.purge_retained(driver)
        self.assertEqual([c.args[0] for c in driver.click.call_args_list], [
            "Manage", "Delete retained data", "Cancel", "Delete retained data", "Delete retained data",
        ])
        self.assertEqual(len(driver.state.call_args_list), 2)
        for previous in driver.state.call_args_list:
            self.assertEqual(previous.args, (None,))
            self.assertTrue(previous.kwargs["retained"])

    def test_broken_copy_is_offered_then_original_is_selected_unchanged(self):
        with tempfile.TemporaryDirectory() as root:
            driver = object.__new__(manager.Manager)
            driver.files = Path(root)
            source = driver.archive(1)
            source.write_bytes(b"original test package")
            key = manager.sha256(source)
            driver.versions = {1: dict(digest=key)}
            driver.read, driver.click, driver.record, driver.state = Mock(), Mock(), Mock(), Mock()
            driver.pick_archive = Mock()
            driver.reject_broken_copy(1)
            broken = driver.files / "Broken.cavetto"
            self.assertEqual([c.args[0] for c in driver.pick_archive.call_args_list], [broken, source])
            self.assertEqual(manager.sha256(source), key)
            self.assertEqual(broken.read_bytes()[:-1], source.read_bytes()[:-1])
            self.assertEqual(broken.read_bytes()[-1] ^ source.read_bytes()[-1], 1)
            driver.state.assert_called_once_with(0)
            driver.record.assert_called_once_with("corrupt-copy-rejected", version=1, original=key,
                                                  damaged=manager.sha256(broken))

    def test_replacing_a_reviewed_file_preserves_its_bytes_but_changes_identity(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root).resolve() / "fixture"
            path.write_bytes(b"damaged")
            observed = recovery.archive_state(path)
            first = path.stat()
            recovery.replace_fault(path, observed)
            self.assertNotEqual(path.stat().st_ino, first.st_ino)
            self.assertEqual(recovery.archive_state(path), observed)
            path.write_bytes(b"changed")
            with self.assertRaises(AssertionError):
                recovery.replace_fault(path, observed)
            self.assertEqual(path.read_bytes(), b"changed")

    def test_ambiguous_test_archive_is_never_damaged(self):
        with tempfile.TemporaryDirectory() as root:
            files = Path(root).resolve()
            base = files / "profile" / "installed-apps" / "system" / "installs"
            matches = [base / app / "release-1.bin" for app in ("first", "other")]
            for path in matches:
                path.parent.mkdir(parents=True)
                path.write_bytes(b"same test package")
            original = manager.sha256(matches[0])
            driver = SimpleNamespace(files=files, record=Mock())
            for oversized in (True, False):
                with self.subTest(oversized=oversized), self.assertRaises(AssertionError):
                    recovery.inject_fault(driver, original, files, oversized=oversized)
                self.assertTrue(all(manager.sha256(p) == original for p in matches))
            driver.record.assert_not_called()

    def test_sparse_fault_extends_only_the_selected_package_and_records_its_digest(self):
        with tempfile.TemporaryDirectory() as root:
            files = Path(root).resolve()
            base = files / "profile" / "installed-apps" / "system" / "installs"
            path = base / "first" / "release-1.bin"
            other = base / "other" / "release-1.bin"
            for item in (path, other):
                item.parent.mkdir(parents=True)
                item.write_bytes(item.parent.name.encode())
            original = manager.sha256(path)
            driver = SimpleNamespace(files=files, record=Mock())
            selected, (size, digest) = recovery.inject_fault(driver, original, files, oversized=True)
            self.assertEqual(selected, path)
            self.assertEqual(size, (32 << 20) + 65)
            self.assertLess(path.stat().st_blocks * 512, size)
            with path.open("rb") as source:
                self.assertEqual(source.read(6), b"first\0")
                source.seek(size - 1)
                self.assertEqual(source.read(), b"\0")
            self.assertEqual(other.read_bytes(), b"other")
            self.assertFalse((files / "fault.bin").exists())
            self.assertNotEqual(digest, original)
            driver.record.assert_called_once_with("damaged", id=recovery.PRIMARY, enabled=False,
                                                  fault="sparse-zero-extension", bytes=size,
                                                  sha256=digest, original_sha256=original)

    def test_registry_transfer_copies_only_the_requested_verified_downloads(self):
        with tempfile.TemporaryDirectory() as root:
            folder = Path(root)
            reader = folder / "reader"
            reader.mkdir()
            (reader / "registry.token").write_bytes(b"private")
            (reader / "trusted.pub").write_bytes(b"key")
            publisher = manager.sha256(reader / "trusted.pub")
            receipts = {}
            for version in (1, 2, 3):
                path = reader / f"copy-{version}.cavetto"
                path.write_bytes(bytes([version]))
                receipts[version] = dict(id="org.example.notes", version=version, publisher=publisher,
                                         digest=manager.sha256(path))
            distribution = SimpleNamespace(reader=reader, receipts=receipts)
            files = folder / "recipient"
            files.mkdir()
            manager.stage_downloads(distribution, files, (1, 3))
            self.assertEqual({p.name for p in files.iterdir()}, {"publisher.pub", "Journal 1.cavetto",
                                                                "Journal 3.cavetto"})
            self.assertEqual(manager.sha256(files / "publisher.pub"), publisher)
            for version in (1, 3):
                self.assertEqual(manager.sha256(files / f"Journal {version}.cavetto"), receipts[version]["digest"])
            valid = receipts[3]
            for field, value in (("id", "other"), ("publisher", "other"), ("version", 2)):
                receipts[3] = {**valid, field: value}
                with self.subTest(field=field), self.assertRaises(AssertionError):
                    manager.stage_downloads(distribution, files, (1, 3))
            receipts[3] = valid
            (reader / "copy-3.cavetto").write_bytes(b"replaced")
            with self.assertRaisesRegex(AssertionError, "differs from its receipt"):
                manager.stage_downloads(distribution, files, (1, 3))

    def test_repair_rejects_false_evidence_for_the_same_version_case(self):
        with tempfile.TemporaryDirectory() as root:
            original = dict(id="app", name="Journal", version=1, publisher="one",
                            capabilities=["storage.app"], digest="original")
            driver = SimpleNamespace(files=Path(root), versions={1: original}, keys="publisher", fetch=Mock())
            path = driver.files / "Changed.cavetto"
            path.write_bytes(b"different signed build")
            different = dict(original, digest=recovery.sha256(path))
            driver.fetch.return_value = different
            self.assertEqual(recovery.alternate(driver), (path, different))
            for field, value in (("id", "other"), ("name", "Another"), ("version", 2),
                                 ("publisher", "other"), ("capabilities", []),
                                 ("digest", "original"), ("digest", "incorrect")):
                driver.fetch.return_value = {**different, field: value}
                with self.subTest(field=field, value=value), self.assertRaises(AssertionError):
                    recovery.alternate(driver)
            driver.versions[1] = different
            driver.fetch.return_value = different
            with self.assertRaises(AssertionError):
                recovery.alternate(driver)

    def test_command_failure_never_publishes_process_arguments(self):
        failure = subprocess.CalledProcessError(2, ["tool", "--secret", "/private/key.pk8"])
        with tempfile.TemporaryDirectory() as root, patch.object(manager, "Publisher", side_effect=failure):
            out = Path(root)
            args = SimpleNamespace(out=out, desktop=Path(__file__), repair=False, repair_rollback=False, compact=False)
            with self.assertRaises(SystemExit) as error:
                manager.run(args)
            summary = (out / "summary.json").read_text()
            self.assertEqual(json.loads(summary)["events"],
                             [{"event": "failure", "phase": "sdk", "kind": "CalledProcessError"}])
            for value in ("--secret", "/private", "key.pk8", root):
                self.assertNotIn(value, summary + str(error.exception))

    def test_trial_identity_and_version_are_checked_independently(self):
        check = object.__new__(manager.Manager)
        check.versions = {1: {"digest": "one"}, 2: {"digest": "two"}}
        check.profile, check.publisher, check.highest = Path("profile"), "trusted", 2
        check.record = Mock()
        record = dict(id="org.example.notes", publisher="trusted", digest="one", version=1,
                      installed=True, enabled=True, sandbox_retained=False, previous=None,
                      highest=2, needs_confirmation=False)
        check.fetch = Mock(return_value={"applications": [record]})
        check.state(1)
        check.fetch.assert_called_once_with("list", "--data-dir", check.profile)
        for key, value in (("version", 2), ("publisher", "wrong"), ("digest", "two"), ("highest", 1),
                           ("needs_confirmation", True), ("enabled", False), ("previous", 2)):
            check.fetch.return_value = {"applications": [{**record, key: value}]}
            with self.subTest(key=key), self.assertRaises(AssertionError):
                check.state(1)
        check.fetch.return_value = {"applications": []}
        with self.assertRaises(AssertionError):
            check.state(None, retained=True)
