#!/usr/bin/env python3
"""Exercise the installed video player via X11, without DevTools or an external player.

Use the prerequisites of run-linux-desktop.py plus FFmpeg for fixture creation.
Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
"""
import argparse
from importlib import import_module
import json
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageChops

from audio_probe import capture_audio
from linux_packages import user_env
from project_sdk import require, sha256, until
from project_x11 import desktop

installed = import_module("run-linux-desktop")


def surface(image, color):
    """Look for a large, solid 16:9 area, excluding icons and transport controls."""
    red, green, blue = image.convert("RGB").split()
    primary, other = (red, blue) if color == "red" else (blue, red)
    mask = ImageChops.subtract(primary, ImageChops.lighter(green, other)).point(lambda p: 255 if p > 195 else 0)
    bounds = mask.getbbox()
    if bounds:
        x, y, end, edge = bounds
        width, height = end - x, edge - y
        if (width >= 150 and abs(width / height - 16 / 9) < 0.05
                and mask.histogram()[255] > width * height * 0.96):
            return bounds


def exercise(binary, work, out, report):
    with desktop(work, dict(os.environ, OMP_THREAD_LIMIT="1")) as session:
        env = user_env(session)
        home = Path(env["XDG_DATA_HOME"]) / "cavetto/apps/foundation"
        home.mkdir(parents=True)
        clip = home / "colors.mp4"
        subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-filter_threads", "1",
                        "-f", "lavfi", "-i", "color=red:s=160x90:r=15",
                        "-f", "lavfi", "-i", "sine=frequency=440", "-t", "60",
                        "-vf", "drawbox=color=blue:t=fill:enable='gte(mod(t,4),2)'",
                        "-threads", "1", "-c:v", "mpeg4", "-c:a", "aac", clip], check=True, timeout=90)
        report.update(clip_sha256=sha256(clip), display="Xvfb + xfwm4", input="XTEST",
                      audio_target="ALSA null + FIFO", frames=[])
        with capture_audio(env, work) as audio:
            with installed.launch(binary, None, work, session, audio.env, report) as window:
                def observe(color, name=None):
                    path = out / ((name or color) + ".png")

                    def visible():
                        window.active()
                        window.screenshot(path)
                        with Image.open(path) as image:
                            return surface(image, color)

                    bounds = until(visible, color + " video surface", timeout=20)
                    report["frames"].append(dict(image=path.name, sha256=sha256(path), bounds=bounds))
                    return bounds

                installed.frame(window, out, report, "home", click="Video")
                installed.frame(window, out, report, "candidate", click="Add video")
                installed.frame(window, out, report, "ready", click="Play")
                red = observe("red")
                blue = observe("blue")
                require(red == blue, "video surface moved during playback")
                until(lambda: audio.snapshot()["nonzero_samples"] >= 4800, "decoded audio", timeout=15)
                installed.frame(window, out, report, "playing", click="Pause")
                installed.frame(window, out, report, "paused", click="Play")
                before = audio.snapshot()["nonzero_samples"]
                until(lambda: audio.snapshot()["nonzero_samples"] >= before + 4800, "resumed audio", timeout=15)
                observe("red", "resumed")
            report["audio"] = audio.snapshot()
            require(not report["audio"]["invalid_samples"], "invalid PCM")
        require(sha256(clip) == report["clip_sha256"], "playback changed the original video")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    binary = args.desktop.resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=False)
    report = dict(desktop_sha256=sha256(binary), status="failed")
    try:
        with tempfile.TemporaryDirectory(prefix="cavetto-installed-video-") as folder:
            exercise(binary, Path(folder), args.out, report)
        report["status"] = "passed"
    finally:
        (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
