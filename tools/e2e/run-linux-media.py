#!/usr/bin/env python3
"""Exercise Linux Foundation media apps with XTEST on an isolated Xvfb desktop.

Run from a workspace containing the Foundation bundles and a native Rune Host.
The CLI locates painted controls. Every application action is a real X11 click.
"""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess

from PIL import Image, ImageChops

from foundation_x11 import FoundationWindow, run_linux_check
from media_scenario import check_preview, exercise_libraries, start_playlist, trim_playlist, verify_libraries
from project_sdk import require, sha256, until
from project_x11 import X11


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


class NativeMedia(FoundationWindow):
    def __init__(self, options, env, host, cli, storage):
        super().__init__(options, env, host, cli)
        self.home = storage
        self.report["player"] = subprocess.check_output(
            ["mpv", "--version"], text=True, env=env).splitlines()[0]
        self.report["frames"] = []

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


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 1152, 1050)
