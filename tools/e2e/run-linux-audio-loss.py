#!/usr/bin/env python3
"""Exercise a real Linux Foundation window with a disappearing audio device.

Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
Use the same --host, --cli, --profile and --out arguments as run-linux-media.py.
Only this private Xvfb session uses the generated ALSA configuration.
"""
import importlib
import json
import os
from pathlib import Path
import tempfile
from unittest.mock import patch

from audio_probe import capture_audio
from foundation_x11 import run_linux_check
from media_scenario import start_playlist
from player_probe import disconnected
from project_sdk import require, sha256, until


media = importlib.import_module("run-linux-media")
WARNING = "No audio output available. Reconnect your audio device and reopen this video."


def moving(view, name):
    first = view.frame(name + "-a")
    view.frame(name + "-b", different=first)


def start_without_output(view, name):
    view.click("video-play", "video-position", "Playing")
    view.node("video-audio-unavailable", WARNING)
    require(view.source_open(), "Audio failure closed the video source")
    moving(view, name)


def leave_video(view):
    view.click("nav-books", "book-candidate", "a.txt")
    view.released()


def exercise(view, audio):
    start_playlist(view)
    view.released()
    view.click("video-subtitle", "video-subtitle-state", "Subtitles loaded")
    view.play("started")
    moving(view, "playing")
    paused = view.seconds(view.click("video-pause", "video-position", "Paused"))
    view.report["paused"] = paused
    view.paused_picture("before-detach", paused)
    view.absent("video-audio-unavailable")
    require(view.source_open(), "Active video lost before disconnect")

    before = audio.snapshot()
    with disconnected(Path(audio.env["ALSA_CONFIG_PATH"])):
        # First exercise reopening the device for the existing paused player.
        start_without_output(view, "muted")
        until(lambda: view.position("Playing") > paused, "resumed video clock", timeout=10)
        resumed = view.seconds(view.click("video-pause", "video-position", "Paused"))
        require(resumed > paused, "Picture stopped with audio")
        view.report["resumed"] = resumed
        view.paused_picture("silent-pause", resumed)
        view.node("video-audio-unavailable", WARNING)
        leave_video(view)

        # A new player must also be usable when no device is available at launch.
        view.click("nav-video", "video-current", "a.mp4")
        start_without_output(view, "unavailable-at-open")
        leave_video(view)
        after = audio.snapshot()
        view.report["audio"]["whileDisconnected"] = {
            field: after[field] - before[field] for field in ("samples", "nonzero_samples", "invalid_samples")
        }
        require(before == after, "Unexpected PCM after disconnect")

    # Follow the recovery instructions visible to the user.
    view.click("nav-video", "video-current", "a.mp4")
    view.play("restored")
    moving(view, "reopened")
    leave_video(view)
    view.report["releasedWhilePlaying"] = True


def main():
    view = None

    def drive(options, env, *, host, cli, storage, **_):
        nonlocal view
        view = media.NativeMedia(options, env, host, cli, storage, audio)
        view.report.update(audioTarget="Private ALSA file and null slave, disconnected during pause")
        originals = media.seed(storage)
        view.report["fixtures"] = originals
        with view.session():
            exercise(view, audio)
        require(all(sha256(storage / name) == old for name, old in originals.items()), "Input changed")

    try:
        with tempfile.TemporaryDirectory(prefix="cv-pause-") as temp, capture_audio(os.environ, Path(temp)) as audio:
            with patch.dict(os.environ, audio.overrides):
                run_linux_check(drive, __doc__, 1152, 1050)
        total = audio.snapshot()
        view.report["audio"]["total"] = total
        require(not total["invalid_samples"] and total["peak"] > .001, "Invalid or absent PCM")
    except Exception:
        if view:
            (view.options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (view.options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_AUDIO_LOSS_PASS", len(view.report["clicks"]))


if __name__ == "__main__":
    main()
