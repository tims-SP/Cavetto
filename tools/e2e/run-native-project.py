#!/usr/bin/env python3
"""Exercise the public notes scaffold on an isolated Linux X11 desktop.

Run with an SDK archive, an unpacked development kit and a new evidence
directory. The test creates a disposable project and sends X11 input to the
native Rune window. The CLI is used for observation, never to synthesize edits.
"""

import argparse
from contextlib import contextmanager, suppress
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time

from PIL import Image, ImageChops

from project_sdk import NotesProject, require, sha256, until
from project_x11 import X11, desktop


@contextmanager
def pinyin(temp, env):
    """Configure Fcitx only within the disposable desktop."""
    profile = Path(env["XDG_CONFIG_HOME"]) / "fcitx5/profile"
    profile.parent.mkdir(parents=True, exist_ok=True)
    profile.write_text("""[Groups/0]
Name=Default
Default Layout=us
DefaultIM=pinyin

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=pinyin
Layout=

[GroupOrder]
0=Default
""")
    env["XMODIFIERS"] = "@im=fcitx"
    with (temp / "fcitx.log").open("w") as log:
        process = subprocess.Popen(
            ["fcitx5", "-D", "--disable=wayland,waylandim,ibusfrontend,kimpanel,notifications,notificationitem"],
            env=env, stdout=log, stderr=subprocess.STDOUT,
        )
    try:
        def started():
            require(process.poll() is None, "Fcitx exited before XIM startup")
            info = subprocess.check_output(["xprop", "-root", "XIM_SERVERS"], env=env, text=True, timeout=10)
            return "@server=fcitx" in info

        until(started, "Fcitx XIM", timeout=30)
        yield
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


def field_contrast(frame, bounds):
    """Sample the first glyphs, excluding border, focus ring and selection."""
    x, y, width, height = bounds
    box = (round(x + 6), round(y + 4), round(x + min(width - 6, 160)), round(y + height - 4))
    with Image.open(frame) as image:
        area = image.convert("RGB").crop(box)
        palette = area.getcolors(area.width * area.height)
    require(palette, "empty text sample")

    def luminance(rgb):
        def linear(n):
            value = n / 255
            return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4

        r, g, b = map(linear, rgb)
        return 0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05

    background = luminance(max(palette)[1])
    ratios = []
    for count, color in palette:
        ink = luminance(color)
        ratios.append((max(ink, background) / min(ink, background), count))
    # Ignore isolated bright/dark pixels. This measures the visible sample,
    # not every antialiased edge of a glyph or every control in the window.
    n = 0
    for ratio, count in sorted(ratios, reverse=True):
        n += count
        if n >= 20:
            return ratio
    raise AssertionError("text sample too small")


class NativeNotes(NotesProject):
    def __init__(self, args, temp):
        super().__init__(args, temp, "native", ["bin/cavetto-dev-host", "bin/cavetto-dev"],
                         {"display": "Xvfb", "input": "X11 XTEST", "ime": "fcitx5-pinyin" if args.ime else None})

    def engine_observation(self):
        target = self.control("engine", "--expect", "spidermonkey")
        generation = target["generation_id"]
        require(generation.startswith("gen-"), "invalid native generation ID")
        return dict(generation=int(generation.removeprefix("gen-")), backend=target["backend"], execution_mode=target["execution_mode"],
                    engine=target["engine_version"])

    @contextmanager
    def start(self, stage, scale, watch, controls=("note-input", "save-note")):
        self.env["WINIT_X11_SCALE_FACTOR"] = str(scale)
        self.log = self.temp / (stage + ".log")
        command = [self.root / "node_modules/.bin/cavetto-app", "dev"]
        if not watch:
            command.append("--no-watch")
        start = time.monotonic()
        with self.log.open("w") as log:
            process = subprocess.Popen(command, cwd=self.root, env=self.env, stdout=log,
                                       stderr=subprocess.STDOUT, start_new_session=True)
        window = None
        try:
            until(lambda: self.ready.exists() or process.poll() is not None, "native ready descriptor", timeout=180)
            require(process.poll() is None, "development tool exited before startup")
            ready = json.loads(self.ready.read_text())
            self.window = window = X11(self.env, ready["pid"])
            observation = self.engine_observation()
            bounds = self.node(controls[0])["bounds"]
            require(bounds["scaleFactor"] == scale, f"unexpected scale {bounds}")
            self.window.screenshot(self.output / (stage + ".png"))
            self.record("started", stage=stage, scale=scale, **observation,
                        launch_to_capture_s=round(time.monotonic() - start, 2), bundle_sha256=sha256(self.bundle))
            for control in controls:
                self.check_map(control, reverse=True)
            yield
            self.window.close()
            require(process.wait(timeout=30) == 0, "abnormal exit after Alt+F4")
            require(not self.ready.exists(), "stale runtime descriptor after exit")
            self.record("closed", stage=stage)
        except Exception as error:
            self.record("failed", stage=stage, error=type(error).__name__, exit_status=process.poll())
            if window and process.poll() is None:
                with suppress(OSError, subprocess.SubprocessError, TimeoutError):
                    window.screenshot(self.output / "failure.png")
            raise
        finally:
            if process.poll() is None:
                process.send_signal(signal.SIGTERM)
                try:
                    process.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()

    def bounds(self, public_id):
        bounds = self.node(public_id)["bounds"]
        require(bounds["coordinateSpace"] == "window-logical", "unexpected coordinate space")
        return tuple(bounds[key] * bounds["scaleFactor"] for key in ("x", "y", "width", "height"))

    def click(self, public_id):
        x, y, width, height = self.bounds(public_id)
        self.window.click(x + width / 2, y + height / 2)

    def value(self, expected, public_id="note-input"):
        seen = None

        def matches():
            nonlocal seen
            item = self.query(public_id)
            if item:
                seen = item.get("value")
            if type(expected) in (int, float) and type(seen) not in (int, float):
                return False  # JSON booleans must not satisfy a numeric slider assertion.
            return seen == expected

        try:
            until(matches, "input value", timeout=25)
        except TimeoutError as error:
            raise AssertionError(f"expected {expected!r}, observed {seen!r}") from error

    def focus(self, public_id):
        until(lambda: (self.query(public_id) or {}).get("states", {}).get("focused"), "focus on " + public_id)

    def clipboard(self, value):
        subprocess.run(["xclip", "-selection", "clipboard", "-in"], env=self.env, text=True, input=value,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True, timeout=10)

    def copy(self, expected):
        self.clipboard("clipboard sentinel")
        self.window.key("ctrl+c")

        def matches():
            copied = subprocess.run(["xclip", "-selection", "clipboard", "-out"], env=self.env,
                                    text=True, capture_output=True, timeout=8)
            return copied.returncode == 0 and copied.stdout == expected

        until(matches, "exact clipboard text", timeout=15)

    def composition(self, before):
        def method(name):
            subprocess.run(["fcitx5-remote", "-s", name], env=self.env, check=True, timeout=10)
            until(lambda: subprocess.check_output(["fcitx5-remote", "-n"], env=self.env, timeout=10,
                                                  text=True).strip() == name, "input method " + name, timeout=15)

        def candidates(visible):
            def matches():
                found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^Fcitx5 Input Window$"],
                                       env=self.env, capture_output=True, check=False, timeout=10)
                require(found.returncode in (0, 1) and not found.stderr, "could not inspect Fcitx candidates")
                return bool(found.stdout.strip()) == visible

            until(matches, "Fcitx candidates " + ("shown" if visible else "hidden"), timeout=15)

        def preedit(keys, expected, filename):
            self.window.type(keys, delay=140)
            candidates(True)
            self.value(expected)
            self.window.active()
            # XIM draws a separate window. Capture the visible client rectangle on
            # this private desktop, otherwise the candidates can be solid black.
            subprocess.run(["import", "-screen", "-window", self.window.wid, self.output / filename],
                           env=self.env, check=True, timeout=20)

        # Rune groups adjacent deletes and IME commits as typing. Move the
        # caret away and back so undo must revert only this composition.
        self.window.key("Left", "Right")
        method("pinyin")
        preedit("nihao", before, "composing.png")
        self.window.key("space")
        candidates(False)
        self.value(before + "你好")
        preedit("zhong", before + "你好", "cancelling.png")
        self.window.key("Escape")
        candidates(False)
        self.value(before + "你好")
        method("keyboard-us")
        self.window.key("ctrl+z")
        self.value(before)
        self.window.key("ctrl+shift+z")
        self.value(before + "你好")
        self.record("composed", language="zh-CN", cancelled_second_preedit=True, atomic_undo_redo=True)
        return before + "你好"

    def edit(self):
        w = self.window
        text = "lease renewal 1942"
        self.click("note-input")
        self.focus("note-input")
        x, y, width, height = self.bounds("note-input")
        w.type(text, delay=48)
        self.status("Unsaved changes")
        self.value(text)
        w.key("End", *["shift+Left"] * 4)
        self.copy("1942")
        w.type("2057", delay=5)
        text = "lease renewal 2057"
        self.value(text)
        w.drag(x + 2, y + height / 2, x + width - 2, y + height / 2)
        self.copy(text)
        w.key("ctrl+x")
        self.value("")
        w.key("ctrl+v")
        self.value(text)
        w.key("Home", "Delete")
        self.value(text[1:])
        w.type("L")
        text = "L" + text[1:]
        self.value(text)
        w.key("End")
        self.clipboard(" · 上海 👩🏽‍💻")
        w.key("ctrl+v")
        text += " · 上海 "
        self.value(text + "👩🏽‍💻")
        w.key("BackSpace")
        self.value(text)
        if self.report["ime"]:
            text = self.composition(text)
        w.key("ctrl+a")
        self.copy(text)
        w.key("End", "Tab")
        self.focus("save-note")
        w.key("Return")
        self.status("Saved")
        w.key("shift+Tab")
        self.focus("note-input")
        self.value(text)
        frame = w.screenshot(self.output / "saved.png")
        with Image.open(self.output / "opening.png") as before, Image.open(frame) as after:
            box = (round(x + 5), round(y + 4), round(x + width - 5), round(y + height - 4))
            difference = ImageChops.difference(before.convert("RGB").crop(box), after.convert("RGB").crop(box))
            require(difference.getbbox(), "input pixels did not change")
        bounds = x, y, width, height
        placeholder = field_contrast(self.output / "opening.png", bounds)
        ink = field_contrast(frame, bounds)
        self.record("field-contrast", placeholder=round(placeholder, 2), text=round(ink, 2))
        require(min(placeholder, ink) >= 4.5, "note text or placeholder has insufficient contrast")
        self.record("saved", keyboard=True, selection=True, clipboard=True, grapheme_delete=True, text=text)
        return text

    def scroll(self, saved):
        """A wheel changes the painted rows and pointer target, without editing the note."""
        w = self.window
        x, y, width, height = self.bounds("note-input")
        self.click("note-input")
        self.focus("note-input")
        w.key("ctrl+End", "Tab")
        self.focus("save-note")
        box = (round(x + 6), round(y + 6), round(x + width - 6), round(y + height - 6))

        def pixels(filename):
            with Image.open(w.screenshot(self.output / filename)) as capture:
                return capture.convert("RGB").crop(box)

        for button, name, offset, expected in (
            ("4", "top", 16, "first"),
            ("5", "bottom", height - 14, "third"),
        ):
            w.active()
            before = pixels("before-scroll-" + name + ".png")
            w.command("mousemove", "--window", w.wid, round(x + 28), round(y + height / 2),
                      "click", "--repeat", 3, "--delay", 110, button)
            until(lambda: ImageChops.difference(before, pixels("scroll-" + name + ".png")).getbbox(),
                  "visible textarea wheel movement " + name, timeout=20)
            w.click(x + 24, y + offset)
            self.focus("note-input")
            w.key("Home", "shift+End")
            self.copy(expected)
            self.value(saved)
            self.status("Saved")
        self.record("scrolled", first_line="first", last_line="third", saved_value_unchanged=True)

    def target_size(self, *controls):
        for control in controls:
            bounds = self.node(control)["bounds"]
            require(min(bounds["width"], bounds["height"]) >= 24,
                    control + " target smaller than 24 logical units")

    def draft_editor(self):
        self.example("draft")
        with self.start("draft", scale=1, watch=False, controls=("draft", "clear")):
            self.target_size("lock", "actions", "clear")
            self.expect_state("clear", "enabled", False)
            self.click("draft")
            self.focus("draft")
            self.window.type("field notes", delay=14)
            self.value("field notes", "draft")
            self.expect_state("actions", "enabled", True)
            self.window.key("Tab")
            self.focus("lock")
            self.window.key("space")
            self.expect_state("lock", "checked", True)
            self.expect_state("draft", "readOnly", True)
            self.expect_state("actions", "enabled", False)
            self.expect_state("clear", "enabled", False)
            self.window.key("shift+Tab")
            self.focus("draft")
            self.window.key("ctrl+a")
            self.window.type("ignored")
            self.value("field notes", "draft")
            self.window.key("ctrl+a")
            self.copy("field notes")
            self.window.key("Tab")
            self.focus("lock")
            self.window.key("space")
            self.expect_state("draft", "readOnly", False)
            self.window.key("Tab")
            self.focus("actions")
            self.window.key("Return")
            self.focus("trim")
            self.target_size("trim", "upper")
            self.window.key("Down")
            self.focus("upper")
            self.value("field notes", "draft")
            self.window.screenshot(self.output / "menu.png")
            self.window.key("Return")
            self.value("FIELD NOTES", "draft")
            self.focus("actions")
            self.window.key("Tab")
            self.focus("clear")
            self.window.key("Return")
            self.focus("cancel")
            self.target_size("cancel", "delete")
            self.window.screenshot(self.output / "confirmation.png")
            self.window.key("Tab")
            self.focus("delete")
            self.window.key("shift+Tab")
            self.focus("cancel")
            self.window.click(3, 3)
            self.window.key("Tab")
            self.focus("delete")
            self.window.key("Escape")
            self.focus("clear")
            self.value("FIELD NOTES", "draft")
            self.window.key("Return")
            self.focus("cancel")
            self.click("delete")
            self.value("", "draft")
            self.expect_state("clear", "enabled", False)
            self.window.screenshot(self.output / "cleared.png")
            self.record("draft-controls", readonly_copy=True, menu_keyboard=True,
                        modal_focus_cycle=True, outside_ignored=True, explicit_confirmation=True)

    def preferences(self):
        self.example("layout")
        with self.start("preferences", scale=1, watch=False, controls=("layout", "picker", "zoom", "section")):
            w = self.window
            self.target_size("layout-page", "picker-trigger", "zoom", "zoom-dec", "zoom-inc")
            self.expect_state("layout-page", "checked", True)
            self.expect_state("layout-book", "enabled", False)
            w.key("Tab")
            self.focus("layout-page")
            w.key("Up")
            self.focus("layout-line")
            self.expect_state("layout-line", "checked", True)
            w.key("Tab")
            self.focus("picker-trigger")
            for confirm in (False, True):
                w.key("Return")
                self.focus("picker-option-line")
                self.expect_state("picker-trigger", "expanded", True)
                w.key("Down")
                self.focus("picker-option-page")
                self.expect_state("layout-line", "checked", True)
                if not confirm:
                    w.screenshot(self.output / "listbox.png")
                w.key("Return" if confirm else "Escape")
                self.focus("picker-trigger")
                self.expect_state("picker-trigger", "expanded", False)
                self.expect_state("layout-page", "checked", confirm)
            self.record("shared-selection", keyboard=True, skipped_disabled=True, escape_preserved=True)
            w.key("Tab")
            self.focus("zoom-dec")
            w.key("Tab")
            self.focus("zoom")
            self.value(1, "zoom")
            initial = self.node("preview")["bounds"]["height"]
            for key, expected in (("Right", 1.1), ("Home", 0.8), ("End", 1.55), ("Left", 1.5)):
                w.key(key)
                self.value(expected, "zoom")
            self.click("zoom-inc")
            self.value(1.55, "zoom")
            self.expect_state("zoom-inc", "enabled", False)
            require(self.node("preview")["bounds"]["height"] > initial, "slider did not resize the preview")
            x, y, width, height = self.bounds("zoom")
            left, right, middle = x + 4, x + width - 4, y + height / 2
            w.click(left, middle)
            self.value(0.8, "zoom")
            self.expect_state("zoom-dec", "enabled", False)
            self.focus("zoom")
            w.screenshot(self.output / "minimum.png")
            box = (round(x), round(y + 3), round(x + width), round(y + height - 3))

            def track(image):
                with Image.open(self.output / image) as capture:
                    return capture.convert("RGB").crop(box)

            original = track("minimum.png")
            w.command("mousemove", "--window", w.wid, round(left), round(middle), "mousedown", "1",
                      "mousemove", "--window", w.wid, round(right), round(middle))

            def preview_changed():
                w.screenshot(self.output / "dragging.png")
                return ImageChops.difference(original, track("dragging.png")).getbbox()

            def preview_restored():
                w.screenshot(self.output / "cancelled.png")
                return ImageChops.difference(original, track("cancelled.png")).getbbox() is None

            try:
                until(preview_changed, "visible slider drag", timeout=20)
                self.value(0.8, "zoom")
                # xdotool --clearmodifiers also releases pressed mouse buttons.
                # Escape has to reach the window while button 1 is still down.
                w.active()
                w.command("key", "Escape")
                until(preview_restored, "cancelled drag restored its initial position", timeout=20)
            finally:
                w.command("mouseup", "1")
            self.value(0.8, "zoom")
            w.drag(left, middle, right, middle)
            self.value(1.55, "zoom")
            self.expect_state("zoom-inc", "enabled", False)
            w.screenshot(self.output / "maximum.png")
            require(ImageChops.difference(original, track("maximum.png")).getbbox(), "slider did not move")
            w.key("Tab")
            self.focus("section-preview")
            w.key("Right")
            self.focus("section-notes")
            self.expect_state("section-notes", "selected", True)
            w.screenshot(self.output / "notes-tab.png")
            w.key("Left")
            self.focus("section-preview")
            self.expect_state("section-preview", "selected", True)
            require(self.node("preview")["bounds"]["height"] > initial,
                    "remounted preview lost the selected font size")
            self.record("preferences", decimal_steps=True, min_max=True, preview_resized=True,
                        drag_preview=True, escape_cancelled=True, drag_committed=True, tabs=True, remounted=True)

    def scenario(self):
        with self.start("opening", scale=1, watch=True):
            self.status("No saved note")
            saved = self.edit()
            previous = self.source.read_text()
            revision = sha256(self.bundle)
            self.source.write_text(previous + "\nconst broken: = ;\n")
            until(lambda: "Debug build failed" in self.log.read_text(), "diagnostic for invalid TSX")
            require(sha256(self.bundle) == revision, "failed build overwrote the debug bundle")
            self.value(saved)
            self.status("Saved")
            self.record("build-rejected")
            updated = "// second edition\n" + previous.replace('"Restored"', '"Restored v2"')
            self.source.write_text(updated.replace("Card, Input, Label", "Card, Textarea, Label")
                                   .replace("<Input id=", "<Textarea id="))
            self.status("Restored v2")
            self.value(saved)
            self.check_map("note-input", reverse=True)
            self.click("note-input")
            self.focus("note-input")
            self.window.key("ctrl+a")
            # Force actual overflow at normal and compact line heights, with
            # CRLF, bare CR, and LF all present in the same clipboard payload.
            middle = "\n".join(f"row {n}" for n in range(6))
            self.clipboard(f"first\r\n第二行\r{middle}\nthird")
            self.window.key("ctrl+v")
            pasted = f"first\n第二行\n{middle}\nthird"
            self.value(pasted)
            self.window.key("ctrl+z")
            self.value(saved)
            self.window.key("ctrl+shift+z")
            self.value(pasted)
            self.window.key("Home", "Up", "End", "Return")
            result = f"first\n第二行\n{middle}\n\nthird"
            self.value(result)
            self.click("save-note")
            self.status("Saved")
            self.window.screenshot(self.output / "multiline.png")
            self.record("reloaded", multiline=True, **self.engine_observation())
            self.scroll(result)
        with self.start("restart", scale=1.5, watch=False):
            self.status("Restored v2")
            self.value(result)
            self.window.resize(1140, 840)
            until(lambda: self.bounds("note-input")[2] < 1140, "resized field")
            self.click("note-input")
            self.focus("note-input")
            self.window.key("ctrl+a")
            self.copy(result)
            self.window.type("fast high dpi input", delay=3)
            self.value("fast high dpi input")
            self.click("save-note")
            self.status("Saved")
            self.window.screenshot(self.output / "resized.png")
            self.record("high-dpi", scale=1.5, saved=True, restored_multiline=True)
        self.draft_editor()
        self.preferences()
        self.record("passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, required=True)
    parser.add_argument("--dev-home", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--offline", action="store_true", help="require cached npm packages")
    parser.add_argument("--ime", action="store_true", help="require Fcitx5 XIM and Pinyin composition")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    print("Evidence directory", args.out.resolve(), flush=True)
    with tempfile.TemporaryDirectory(prefix="cavetto-native-") as scratch:
        temp = Path(scratch)
        project = NativeNotes(args, temp)
        with desktop(temp, project.env) as env:
            project.env = env
            if args.ime:
                with pinyin(temp, env):
                    project.scenario()
            else:
                project.scenario()


if __name__ == "__main__":
    main()
