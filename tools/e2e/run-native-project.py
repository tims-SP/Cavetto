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


class NativeNotes(NotesProject):
    def __init__(self, args, temp):
        super().__init__(args, temp, "native", ["bin/cavetto-dev-host", "bin/cavetto-dev"],
                         {"display": "Xvfb", "input": "X11 XTEST", "ime": "fcitx5-pinyin" if args.ime else None})

    @contextmanager
    def start(self, stage, scale, watch):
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
            target = self.control("engine", "--expect", "spidermonkey")
            require(target["execution_mode"] == "native-window" and target["backend"] == "rune",
                    "expected a native Rune window")
            bounds = self.node("note-input")["bounds"]
            require(bounds["scaleFactor"] == scale, f"unexpected scale {bounds}")
            self.window.screenshot(self.output / (stage + ".png"))
            self.record("started", stage=stage, scale=scale, backend=target["backend"],
                        execution_mode=target["execution_mode"], engine=target["engine_version"],
                        launch_to_capture_s=round(time.monotonic() - start, 2), bundle_sha256=sha256(self.bundle))
            self.check_map("note-input")
            self.check_map()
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

    def value(self, expected):
        seen = None

        def matches():
            nonlocal seen
            item = self.query("note-input")
            if item:
                seen = item.get("value")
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

        method("pinyin")
        self.window.type("nihao", delay=140)
        self.window.screenshot(self.output / "composing.png")
        self.value(before)
        self.window.key("space")
        self.value(before + "你好")
        self.window.type("zhong", delay=140)
        self.window.key("Escape")
        self.value(before + "你好")
        method("keyboard-us")
        self.record("composed", language="zh-CN", cancelled_second_preedit=True)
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
            self.check_map("note-input")
            self.click("note-input")
            self.focus("note-input")
            self.window.key("ctrl+a")
            self.clipboard("first\r\n第二行\rthird")
            self.window.key("ctrl+v")
            self.value("first\n第二行\nthird")
            self.window.key("Home", "Up", "End", "Return")
            result = "first\n第二行\n\nthird"
            self.value(result)
            self.click("save-note")
            self.status("Saved")
            self.window.screenshot(self.output / "multiline.png")
            self.record("reloaded", multiline=True)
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
