"""Shared native window checks on a private X11 desktop.

The Foundation CLI provides only control discovery and committed Scene state.
Test actions use XTEST against the visible application window.
"""
import argparse
from contextlib import contextmanager, suppress
import importlib
import os
from pathlib import Path
import tempfile

from project_sdk import require, sha256, until
from project_x11 import X11, desktop

foundation = importlib.import_module("run-foundation-cli")


class FoundationWindow:
    """Operate only on the actual client launched in this private display."""

    def __init__(self, options, env, host, cli):
        self.options, self.env = options, env
        self.host, self.cli = host, cli
        self.scale = getattr(options, "scale", 1.0)
        self.client = tuple(round(n * self.scale) for n in (options.width, options.height))
        suffix = ".js" if options.profile == "release" else ".debug.js"
        apps = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
                "home", "images", "books", "video")
        files = [options.host, options.cli, options.feed, *(Path("dist") / (app + suffix) for app in apps)]
        self.report = {
            "bundleProfile": options.profile, "display": "Xvfb", "input": "X11 XTEST",
            "width": options.width, "height": options.height, "scale": self.scale,
            "inputs": {path.name: sha256(path) for path in files},
            "captures": {}, "clicks": [], "exits": [],
        }

    @contextmanager
    def session(self):
        with self.host() as process:
            self.window = X11(self.env, process.pid)
            self.pid = process.pid
            try:
                geometry = self.window.command("getwindowgeometry", "--shell", self.window.wid)
                fields = dict(line.split("=", 1) for line in geometry.splitlines() if "=" in line)
                actual = (int(fields["WIDTH"]), int(fields["HEIGHT"]))
                self.report.setdefault("clientSizes", []).append(actual)
                require(actual == self.client, f"Requested {self.client} but the X11 client opened at {actual}")
                engine = self.cli("engine", "--expect", "spidermonkey")
                self.report.update(engine=engine["engine"], engineVersion=engine["engine_version"],
                                   host=engine["execution_mode"])
                yield
                self.window.close()
                code = process.wait(timeout=30)
                require(code == 0, f"Unexpected desktop exit {code}")
                self.report["exits"].append(code)
            except Exception:
                if process.poll() is None:
                    with suppress(Exception):
                        self.activate()
                        self.snapshot("failure")
                        self.window.close()
                        process.wait(timeout=10)
                raise

    def activate(self):
        self.window.command("windowactivate", "--sync", self.window.wid)
        self.window.active()

    def node(self, name, text="", minimum=0):
        def painted():
            data = self.cli("query", "--id", name)
            items = data.get("matches", [])
            if not data["boundsConsistent"] or len(items) != 1 or data["sceneRevision"] < minimum:
                return None
            if text not in items[0].get("name", ""):
                return None
            return items[0], data["sceneRevision"]
        return until(painted, f"{name} containing {text!r}", timeout=45)

    @staticmethod
    def bounds(node):
        box = node["bounds"]
        require(box["coordinateSpace"] == "window-logical", "Unexpected coordinate space")
        return tuple(round(box[field] * box["scaleFactor"]) for field in ("x", "y", "width", "height"))

    def click(self, name, expected, text=""):
        target, before = self.node(name)
        require(target["bounds"]["scaleFactor"] == self.scale, f"Unexpected input scale for {name}")
        x, y, width, height = self.bounds(target)
        point = [x + width // 2, y + height // 2]
        require(width > 0 and height > 0 and 0 < point[0] < self.client[0]
                and 0 < point[1] < self.client[1], f"{name} outside the visible desktop")
        self.window.click(*point)
        item, committed = self.node(expected, text, before + 1)
        self.report["clicks"].append({"id": name, "point": point, "before": before,
                                      "committed": committed, "observed": expected})
        print(f"{name} → {expected} at {committed}", flush=True)
        return item

    def snapshot(self, name, window=None):
        path = self.options.out / (name + ".png")
        (window or self.window).screenshot(path)
        self.report["captures"][name] = sha256(path)
        return path


def run_linux_check(driver, description, width, height, *, resize=False, scaling=False):
    require(__debug__, "Foundation checks require Python assertions")
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("--host", type=Path, default=Path("target/debug/cavetto-dev-host"))
    parser.add_argument("--cli", type=Path, default=Path("target/debug/cavetto-dev"))
    parser.add_argument("--feed", type=Path, default=Path("apps/foundation/welcome.xml"))
    parser.add_argument("--profile", choices=("debug", "release"), default="release")
    parser.add_argument("--out", type=Path, required=True)
    if resize:
        parser.add_argument("--width", type=int, default=width)
        parser.add_argument("--height", type=int, default=height)
    else:
        parser.set_defaults(width=width, height=height)
    if scaling:
        parser.add_argument("--scale", type=float, choices=(1, 1.25, 1.5, 2), default=1.0)
    options = parser.parse_args()
    options.android_serial = options.ios_udid = None
    options.signed = False
    options.out.mkdir(parents=True, exist_ok=True)
    require(not any(options.out.iterdir()), "Use an empty evidence directory")
    with tempfile.TemporaryDirectory(prefix="cavetto-foundation-") as temp:
        root = Path(temp)
        scale = getattr(options, "scale", 1.0)
        screen = (max(1920, round(options.width * scale) + 96),
                  max(1300, round(options.height * scale) + 96))
        with desktop(root, os.environ, size=screen) as env:
            env["WINIT_X11_SCALE_FACTOR"] = str(scale)
            foundation.verify(options, env, root, driver=lambda **kw: driver(options, env, **kw))
