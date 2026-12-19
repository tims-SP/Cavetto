#!/usr/bin/env python3
"""Exercise Linux Foundation media apps with XTEST on an isolated Xvfb desktop.

Run from a workspace containing the Foundation bundles and a native GPUI Host.
The CLI locates painted controls. Every application action is a real X11 click.
"""
import argparse
from contextlib import contextmanager, suppress
import hashlib
import importlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from PIL import Image, ImageChops

from media_scenario import check_preview, exercise_libraries, start_playlist, trim_playlist, verify_libraries
from project_sdk import require, sha256, until
from project_x11 import X11, desktop

foundation = importlib.import_module("run-foundation-cli")


def seed(home):
    """Supply only files a user could have put in Home."""
    home.mkdir(parents=True, exist_ok=True)
    small = Image.new("RGB", (3, 2))
    small.putdata([(255, 0, 0), (0, 255, 0), (0, 0, 255),
                   (128, 128, 128), (5, 125, 245), (255, 255, 255)])
    small.save(home / "a.jpg")
    small.save(home / "b.png")
    (home / "a.txt").write_text("Chapter 1\nAnother story", encoding="utf-8")
    (home / "b.txt").write_text("第1章\n江上有清风。\n第三段", encoding="utf-8")
    (home / "captions.srt").write_text("1\n00:00:00,000 --> 00:00:59,900\nLocal subtitle\n")
    subprocess.run(["ffmpeg", "-loglevel", "error", "-nostdin", "-f", "lavfi", "-i",
                    "testsrc2=s=160x90:r=15", "-f", "lavfi", "-i", "sine=frequency=440", "-t", "60",
                    "-threads", "1", "-c:v", "mpeg4", "-c:a", "aac", home / "a.mp4"], check=True, timeout=90)
    shutil.copyfile(home / "a.mp4", home / "b.mp4")
    return {p.name: sha256(p) for p in home.iterdir() if p.is_file()}


class NativeMedia:
    def __init__(self, options, env, host, cli, storage):
        self.options, self.env = options, env
        self.host, self.cli, self.home = host, cli, storage
        suffix = ".js" if options.profile == "release" else ".debug.js"
        apps = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
                "home", "images", "books", "video")
        files = [options.host, options.cli, options.feed, *(Path("dist") / (app + suffix) for app in apps)]
        self.report = {
            "bundleProfile": options.profile, "display": "Xvfb", "input": "X11 XTEST",
            "player": subprocess.check_output(["mpv", "--version"], text=True, env=env).splitlines()[0],
            "inputs": {path.name: sha256(path) for path in files},
            "captures": {}, "clicks": [], "exits": [], "frames": [],
        }

    @contextmanager
    def session(self):
        with self.host() as process:
            self.window = X11(self.env, process.pid)
            self.pid = process.pid
            try:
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
        x, y, width, height = self.bounds(target)
        point = [x + width // 2, y + height // 2]
        require(width > 0 and height > 0 and 0 < point[0] < self.options.width
                and 0 < point[1] < self.options.height, f"{name} outside the visible desktop")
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

    def preview(self, name):
        x, y, width, height = self.bounds(self.node("image-preview")[0])
        with Image.open(self.snapshot(name)) as shot:
            check_preview(shot.crop((x, y, x + width, y + height)), name)

    def read_home(self, name):
        path = (self.home / name).resolve(strict=True)
        require(path.is_relative_to(self.home.resolve()) and path.is_file(), "Unexpected Home target")
        data = {"sha": sha256(path), "bytes": path.stat().st_size}
        if path.suffix == ".png":
            with path.open("rb") as raw:
                data["signature"] = list(raw.read(8))
            with Image.open(path) as image:
                data.update(size=list(image.size), pixels=list(image.convert("RGBA").tobytes()))
        elif path.suffix == ".md":
            data["text"] = path.read_text(encoding="utf-8")
        return data

    def player_window(self):
        found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^Cavetto Video$"],
                               env=self.env, capture_output=True, text=True, timeout=10)
        return found.stdout.strip() if found.returncode == 0 else None

    def verify_video(self):
        self.click("video-subtitle", "video-subtitle-state", "Subtitles loaded")
        self.click("video-clear-subtitle", "video-status", "Subtitles cleared")
        self.node("video-subtitle-state", "Load a subtitle file")
        self.click("video-subtitle", "video-subtitle-state", "Subtitles loaded")
        self.click("video-play", "video-position", "Playing")
        wid = until(self.player_window, "visible player", timeout=30)
        pid = int(self.window.command("getwindowpid", wid))
        status = Path(f"/proc/{pid}/status").read_text().splitlines()
        parent = next(line.split()[1] for line in status if line.startswith("PPid:"))
        require(int(parent) == self.pid, "Player must be a child of the tested host")
        player = X11(self.env, pid)
        player.command("windowsize", player.wid, 416, 234, "windowmove", player.wid, 1330, 120)

        def changing_frame():
            name = "frame-" + str(len(self.report["frames"]))
            frame = self.snapshot(name, player)
            with Image.open(frame) as image:
                rgb = image.convert("RGB")
                red, green, blue = rgb.split()
                contrast = max(ImageChops.difference(red, ch).getextrema()[1] for ch in (green, blue))
                colors = rgb.getcolors(maxcolors=500)
                digest = hashlib.sha256(rgb.tobytes()).hexdigest()
            if contrast <= 150 or colors is not None:
                return False
            if digest in self.report["frames"]:
                return False
            self.report["frames"].append(digest)
            return True

        until(changing_frame, "first color video frame", timeout=20)
        until(changing_frame, "next distinct color video frame", timeout=20)
        self.activate()
        stopped = self.click("video-pause", "video-position", "Paused")
        position = float(stopped["name"].split("s")[0])
        require(position > 0, "No playback progress")
        self.click("video-forward", "video-status", "Seek")
        expected = position + 10
        self.node("video-position", f"{expected:.1f}s · Paused")
        self.report["seek"] = expected
        self.click("nav-books", "book-bookmark", "Remove bookmark")
        until(lambda: not self.player_window() and not Path(f"/proc/{pid}").exists(),
              "released player and child process", timeout=20)
        self.report["playerReleased"] = True
        self.click("nav-video", "video-position", "Paused")
        return expected


def drive(options, env, *, host, cli, storage, **_):
    view = NativeMedia(options, env, host, cli, storage)
    originals = seed(storage)
    try:
        with view.session():
            exports = exercise_libraries(view, view.read_home, view.preview)
            start_playlist(view)
            expected = view.verify_video()
            trim_playlist(view)
        with view.session():
            verify_libraries(view, view.read_home, view.preview, exports)
            restored = view.click("nav-video", "video-position", "Paused")
            position = float(restored["name"].split("s")[0])
            require(abs(position - expected) <= 0.2, "Restored checkpoint differs from seek")
            view.node("video-current", "a.mp4")
            require(not view.player_window(), "Opening a playlist must not autoplay")
            view.report["restored"] = position
            view.snapshot("restored-playlist")
        require(all(sha256(storage / name) == old for name, old in originals.items()), "Original file changed")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_MEDIA_PASS", len(view.report["clicks"]))


def main():
    require(__debug__, "Media checks require Python assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", type=Path, default=Path("target/debug/cavetto-dev-host"))
    parser.add_argument("--cli", type=Path, default=Path("target/debug/cavetto-dev"))
    parser.add_argument("--feed", type=Path, default=Path("apps/foundation/welcome.xml"))
    parser.add_argument("--profile", choices=("debug", "release"), default="release")
    parser.add_argument("--out", type=Path, required=True)
    options = parser.parse_args()
    options.android_serial = options.ios_udid = None
    options.signed = False
    options.width, options.height = 1152, 1050
    options.out.mkdir(parents=True, exist_ok=True)
    require(not any(options.out.iterdir()), "Use an empty evidence directory")
    with tempfile.TemporaryDirectory(prefix="cavetto-media-") as temp:
        root = Path(temp)
        with desktop(root, os.environ) as env:
            foundation.verify(options, env, root, driver=lambda **kw: drive(options, env, **kw))


if __name__ == "__main__":
    main()
