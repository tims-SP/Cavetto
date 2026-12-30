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
import re
import tempfile
import time

from PIL import Image

from audio_probe import capture_audio
from linux_packages import user_env
from project_sdk import require, sha256, until
from project_x11 import desktop, ocr
from video_window import make_clip, surface

installed = import_module("run-linux-desktop")


def exercise(binary, work, out, report):
    with desktop(work, dict(os.environ, OMP_THREAD_LIMIT="1")) as session:
        env = user_env(session)
        home = Path(env["XDG_DATA_HOME"]) / "cavetto/apps/foundation"
        home.mkdir(parents=True)
        clip = home / "colors.mp4"
        make_clip(clip)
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
                started = time.monotonic()
                paused = out / "paused.png"

                def stopped():
                    window.active()
                    window.screenshot(paused)
                    with Image.open(paused) as image:
                        color = next((c for c in ("red", "blue") if surface(image, c) == red), None)
                        if color and installed.button(image.convert("RGB"), "Play", session):
                            return color

                color = until(stopped, "paused picture with Play control", timeout=10)
                report["frames"].append(dict(image=paused.name, sha256=sha256(paused), bounds=red))
                report["pause_seconds"] = time.monotonic() - started
                require(report["pause_seconds"] < 10, "pause was not acknowledged promptly")
                before = audio.snapshot()["nonzero_samples"]
                # Observe a full fixture color period, well before the natural end of the clip.
                start = time.monotonic()
                until(lambda: time.monotonic() - start >= 2.1, "pause observation", timeout=5)
                report["paused_samples"] = audio.snapshot()["nonzero_samples"] - before
                require(report["paused_samples"] == 0, "audio kept playing after pause")
                installed.frame(window, out, report, "resume", click="Play")
                with Image.open(out / "resume.png") as image:
                    require(surface(image, color) == red, "paused movie changed or disappeared")
                until(lambda: audio.snapshot()["nonzero_samples"] >= before + 4800, "resumed audio", timeout=15)
                require(observe("blue" if color == "red" else "red", "resumed") == red,
                        "resume did not restore the movie")
            report["audio"] = audio.snapshot()
            require(not report["audio"]["invalid_samples"], "invalid PCM")
        require(sha256(clip) == report["clip_sha256"], "playback changed the original video")


def checkpoint(binary, work, out, report):
    """Save at 10s, reopen the installed player and distinguish resume from a restart."""
    out.mkdir()
    with desktop(work, dict(os.environ, OMP_THREAD_LIMIT="1")) as session:
        env = user_env(session)
        home = Path(env["XDG_DATA_HOME"]) / "cavetto/apps/foundation"
        home.mkdir(parents=True)
        clip = home / "harbor.mp4"
        track = home / "harbor.vtt"
        make_clip(clip, checkpoint=True)
        track.write_text("WEBVTT\n\n00:00:10.000 --> 00:00:20.000\nBright Harbor\n", encoding="utf-8")
        report.update(clip_sha256=sha256(clip), track_sha256=sha256(track), frames=[])

        def capture(name, *, playing=False):
            path = out / (name + ".png")

            def ready():
                window.active()
                window.screenshot(path)
                with Image.open(path) as image:
                    require(image.size == (960, 680), "unexpected default window size")
                    if playing:
                        bounds = surface(image, "blue")
                        if not bounds:
                            return None
                        caption = image.crop((0, bounds[3], 705, image.height - 40))
                        if "Bright Harbor" in ocr(caption, session):
                            return dict(bounds=bounds, caption="Bright Harbor")
                    else:
                        text = ocr(image, session)
                        if re.search(r"\b10\.0s\b.{0,4}Paused", text) and "Subtitles loaded" in text:
                            return dict(seconds=10, state="paused", subtitles="loaded")

            observed = until(ready, "visible " + name, timeout=15)
            report["frames"].append(dict(image=path.name, sha256=sha256(path), **observed))

        with capture_audio(env, work) as audio:
            with installed.launch(binary, None, work, session, audio.env, report) as window:
                installed.frame(window, out, report, "home", click="Video")
                installed.frame(window, out, report, "candidate", click="Add video")
                installed.frame(window, out, report, "load", click="Load subtitles", primary=False)
                installed.frame(window, out, report, "seek", click="Forward 10s", primary=False)
                capture("saved")

            index, = home.parents[1].rglob("videos.json")
            saved = json.loads(index.read_bytes())
            seconds = saved["positions"][saved["current"]]
            require(seconds == 10, "incorrect saved position")
            report.update(seconds=seconds, index_sha256=sha256(index))
            with installed.launch(binary, None, work, session, audio.env, report) as window:
                installed.frame(window, out, report, "reopen", click="Video")
                capture("restored")
                require(audio.snapshot()["nonzero_samples"] == 0, "unexpected audio before Play")
                start = time.monotonic()
                installed.frame(window, out, report, "resume", click="Play")
                capture("continued", playing=True)
                until(lambda: audio.snapshot()["nonzero_samples"] >= 4800, "resumed tone", timeout=8)
                report["resume_seconds"] = time.monotonic() - start
                require(report["resume_seconds"] < 9.5, "cannot rule out playback from the beginning")
            report["audio"] = audio.snapshot()
            require(not report["audio"]["invalid_samples"], "invalid resumed PCM")
        require(sha256(clip) == report["clip_sha256"] and sha256(track) == report["track_sha256"],
                "playback changed the movie or subtitles")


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
        report["checkpoint"] = {}
        with tempfile.TemporaryDirectory(prefix="cavetto-restart-") as folder:
            checkpoint(binary, Path(folder), args.out / "checkpoint", report["checkpoint"])
        require(sha256(binary) == report["desktop_sha256"], "desktop changed during playback")
        report["status"] = "passed"
    finally:
        (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
