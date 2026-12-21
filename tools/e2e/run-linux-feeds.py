#!/usr/bin/env python3
"""Verify local subscriptions from the ordinary Linux desktop using XTEST and the XDG chooser."""
import argparse
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import shutil
import tempfile

from PIL import Image, ImageOps

from dev_credentials import control_env
from manager_x11 import (button_text, choose, has_phrase, manager_buttons, portal_desktop,
                         running, text_point, words)
from project_sdk import require, sha256, until
from project_x11 import X11, ocr


TITLE = "Autumn harvest"
BODY = "Fresh apples at the market."
WELCOME = "Save a story for later"
SECOND = "Bring your own reading list"
SESSION = "Spring garden"
CLIENT = (960, 680)


def rss(title):
    return (f'<rss version="2.0"><channel><title>Farm news</title>'
            f'<item><title>{title}</title><description>{BODY}</description></item>'
            "</channel></rss>")


class Reader:
    def __init__(self, args, root, env, report):
        self.args, self.root, self.env, self.report = args, root, env, report
        self.capture = root / "client.png"
        self.buttons = {}
        self.previous_pixels = None

    @contextmanager
    def launch(self, phase, *, old=False, override=None):
        binary = self.args.previous if old else self.args.desktop
        arguments = [binary, "--data-dir", self.root / "profile"]
        if override:
            arguments.extend(["--feed", override])
        self.report["launches"].append({"phase": phase, "executable": sha256(binary),
                                        "override": override is not None})
        with running(arguments, self.root, self.env) as process:
            self.window = X11(self.env, process.pid)
            self.click(phase + "-home", "Reader", "Cavetto", "Canvas")
            yield
            self.window.close()
            require(process.wait(30) == 0, "Desktop failed to exit cleanly")
            self.report["launches"][-1]["exit"] = 0

    def point(self, image, label):
        # Match the drawn text. Accept dark primary labels by reading the
        # actual button region if the rest of the window has inverse contrast.
        if label in {"Reader", "Home", "Apps", "Board"}:
            # Exclude mentions in the adjacent Board help and the recent list.
            left, top, right, bottom = {
                "Reader": (4, 68, 620, 244),
                "Board": (4, 52, 380, 103),
            }.get(label, (150, 0, 820, 52))
            crop = image.crop((left, top, right, bottom)).convert("L")
            cut = ImageOps.invert(crop).resize((crop.width * 2, crop.height * 2))
            for mode in (11, 6):
                point = text_point(cut, label, self.env, mode=mode)
                if point:
                    return left + point[0] // 2, top + point[1] // 2
            return None
        if label in {"Open feed", "Enable local feeds"}:
            return self.action(image, label, wide=True)
        if label in {"Add to board", "Save as", "Documents", "Update Reader", "Allow sharing"}:
            # Body text on the previous page can mention the next action.
            # Only the painted primary button is an activation target.
            return self.action(image, label, bright=True)
        for mode in (6, 11):
            point = text_point(image, label, self.env, mode=mode)
            if point:
                return point
        return self.action(image, label)

    def action(self, image, label, *, wide=False, bright=False):
        for bounds in manager_buttons(image, min_width=600 if wide else 34, height_range=(25, 42)):
            left, top, right, bottom = bounds
            if bright and (top < 104 or image.getpixel((left + 8, top + 4))[0] < 128):
                continue
            cut = button_text(image, bounds)
            key = (cut.size, cut.tobytes())
            if key not in self.buttons:
                self.buttons[key] = words(ocr(cut, self.env, 7))
            if self.buttons[key] == words(label):
                return (left + right) // 2, (top + bottom) // 2

    def frame(self, name, *expected, target=None, absent=()):
        print(name, flush=True)
        last = None

        def painted():
            nonlocal last
            self.window.active()
            self.window.screenshot(self.capture)
            with Image.open(self.capture) as source:
                image = source.convert("RGB")
            pixels = image.tobytes()
            # An XTEST click may still be queued when the next capture starts.
            # Each step in this flow requires a visible state transition.
            if image.size != CLIENT or pixels == last or pixels == self.previous_pixels:
                return None
            last = pixels
            remaining = set(expected)
            for mode in (6, 11):
                reading = ocr(image, self.env, mode)
                remaining = {term for term in remaining if not has_phrase(reading, term)}
                if not remaining:
                    break
            for term in remaining:
                if term not in {"Open feed", "Save as", "Show receipt", "Revoke", "Add to board"} or not self.point(image, term):
                    return None
            if any(self.point(image, label) for label in absent):
                return None
            return self.point(image, target) if target else True

        try:
            result = until(painted, name, timeout=40)
        except TimeoutError:
            shutil.copyfile(self.capture, self.args.out / (name + "-timeout.png"))
            raise
        self.previous_pixels = last
        dest = self.args.out / (name + ".png")
        shutil.copyfile(self.capture, dest)
        self.report["frames"].append({"name": name, "sha256": sha256(dest),
                                       "visible": expected, "absent": absent})
        return result

    def click(self, name, label, *expected, absent=()):
        point = self.frame(name, *expected, target=label, absent=absent)
        self.window.click(*point)
        self.report["frames"][-1]["click"] = {"label": label, "at": point}

    def pick(self, name, source, *expected):
        self.click(name, "Open feed", *expected)
        try:
            choose(self.window, "Open one document for feed-reader", source, cancel_button=source is None)
        except TimeoutError:
            # Only the Cavetto client may be recorded, never the system picker.
            if self.window.command("getactivewindow") == self.window.wid:
                self.window.screenshot(self.args.out / (name + "-picker-timeout.png"))
            raise
        self.report["frames"][-1]["picker"] = "cancel" if source is None else "open"

    def upgrade(self):
        with self.launch("previous", old=True):
            self.click("first-article", "Next", WELCOME, "Feed reader")
            self.frame("previous-position", SECOND)
        with self.launch("upgrade"):
            self.click("previous-role", "Source", WELCOME, "Continue reading")
            self.click("old-permissions", "Enable local feeds", "Welcome feed", "Reader update")
            self.click("review", "Cancel", "one file at a time", "sharing with Board")
            self.click("cancel-update", "Enable local feeds", "reading list is unchanged")
            self.click("consent", "Update Reader", "one file at a time", "sharing with Board")
            self.click("updated", "Apps", "Reader updated", "Open feed", "sharing is off")
            self.click("permission-lost", "Review access", "Not allowed")
            self.click("allow", "Allow sharing", "Allow Board to read")
            self.click("restored", "Home", "Revoke", "Access allowed for the current installation",
                       absent=("Review access", "Allow sharing"))
            self.click("return", "Reader", "Canvas")
            self.click("resume", "Continue reading", WELCOME)
            self.frame("same-position", SECOND, "Add to board", absent=("Article sharing is off",))
        with self.launch("enabled"):
            self.click("version-kept", "Source", WELCOME)
            self.frame("new-permissions", "Open feed", "Welcome feed", absent=("Enable local feeds",))

    def ordinary(self):
        source = self.root / "Farm news.xml"
        source.write_text(rss(TITLE))
        bad = self.root / "Invalid.rss"
        bad.write_text("<rss><channel><item>")
        oversize = self.root / "Oversize.xml"
        oversize.write_bytes(b"x" * (2 * 1024 * 1024 + 1))
        with self.launch("fresh"):
            self.click("reader", "Source", WELCOME)
            self.pick("source", None, "Welcome feed")
            self.pick("cancel", source, WELCOME, "Selection cancelled")
            self.pick("import", bad, "Local feed", TITLE, BODY, "private copy is saved")
            self.pick("invalid", oversize, "valid UTF", TITLE, BODY)
            self.click("oversized", "Close", "no larger than", TITLE, BODY)
            self.click("read", "Add to board", TITLE, BODY, "Source", absent=("Open feed",))
            self.click("board", "Save as", TITLE, "Staging board")
            self.click("destination", "Documents", TITLE, "Archive", "Cavetto Home")
            self.frame("saved", "Verified", "Show receipt")
            content = f"{TITLE}\n\n{BODY}\n".encode()
            digest = hashlib.sha256(content).hexdigest()
            path = self.root / "profile" / "apps" / "foundation" / "Documents" / f"article-{digest[:16]}.txt"
            require(path.read_bytes() == content, "Saved article differs from the selected RSS")
            self.report["receipt"] = {"bytes": len(content), "sha256": digest}
        source.write_text(rss(SESSION))
        with self.launch("session", override=source):
            self.click("override", "Source", SESSION)
            self.frame("read-only", "Session feed", "specified feed", absent=("Open feed",))
        source.unlink()
        with self.launch("restored"):
            self.click("from-copy", "Source", TITLE, BODY)
            self.click("local-source", "Board", "Local feed", TITLE)
            self.frame("restored-board", "Staging board", TITLE, "Save as")
            require(path.read_bytes() == content, "Saved article changed after relaunch")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop", type=Path, required=True)
    parser.add_argument("--previous", type=Path, help="Use a bundled v1 Reader, then test the upgrade")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--portal-prefix", type=Path, default=Path("/usr"))
    args = parser.parse_args()
    args.desktop = args.desktop.resolve(strict=True)
    if args.previous:
        args.previous = args.previous.resolve(strict=True)
    args.out.mkdir(parents=True)
    report = {"flow": "upgrade" if args.previous else "local-feed", "launches": [], "frames": []}
    try:
        with tempfile.TemporaryDirectory(prefix="cavetto-feeds-") as folder:
            root = Path(folder).resolve()
            with portal_desktop(root, control_env(), args.portal_prefix.resolve()) as env:
                page = Reader(args, root, env, report)
                if args.previous:
                    page.upgrade()
                else:
                    page.ordinary()
        report["passed"] = True
    finally:
        (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
