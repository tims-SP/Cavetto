#!/usr/bin/env python3
"""FTR-ECO-002. Move a Home video between launches, then retry the saved entry."""
import importlib
import json
import os
from pathlib import Path
import tempfile
from unittest.mock import patch

from audio_probe import capture_audio
from foundation_x11 import run_linux_check
from project_sdk import require, sha256

media = importlib.import_module("run-linux-media")


def exercise(options, env, *, host, cli, storage, **_):
    view = media.NativeMedia(options, env, host, cli, storage, audio)
    media.seed(storage)
    original = storage / "a.mp4"
    moved = storage / "moved.mp4"
    digest = sha256(original)
    try:
        with view.session():
            view.click("nav-video", "video-candidate", "a.mp4")
            view.click("video-import", "video-current", "a.mp4")
            view.click("video-subtitle", "video-subtitle-state", "Subtitles loaded")
            view.click("video-forward", "video-position", "10.0s")
            view.absent("video-source-help")

        index, = storage.parents[1].rglob("videos.json")
        checkpoint = index.read_bytes()
        saved = json.loads(checkpoint)
        require(saved["positions"][saved["current"]] == 10, "No saved position")
        original.rename(moved)
        with view.session():
            view.click("nav-video", "video-position", "10.0s · Paused")
            view.node("video-current", "a.mp4")
            view.node("video-subtitle-state", "Subtitles loaded")
            view.absent("video-output")
            view.snapshot("unlisted")
            status = view.node("video-status")[0]["name"]
            require("not listed" in status, f"Unexpected unlisted status: {status}")
            help_label, _ = view.node("video-source-help", "Cavetto Home")
            view.report["hint"] = help_label["name"]
            box = view.bounds(help_label)
            require(box[3] >= 16 and 0 <= box[1] <= options.height - box[3], "Recovery hint outside window")
            view.click("video-remove", "video-warning", "saved position and subtitles")
            view.snapshot("warning")
            view.click("video-remove-cancel", "video-remove")
            require(index.read_bytes() == checkpoint, "Cancellation changed the saved entry")

            # Retry from the same painted screen without refreshing its scan.
            moved.rename(original)
            view.play("resumed")
            view.absent("video-source-help")
            paused = view.seconds(view.click("video-pause", "video-position", "Paused"))
            require(10 <= paused < 20, "Retry did not resume the saved segment")
            view.paused_picture("restored", paused)
            view.click("nav-books", "book-empty")
            view.released()
        restored = json.loads(index.read_bytes())
        for field in ("current", "playlist", "subtitles"):
            require(saved[field] == restored[field], "Restoring the file changed " + field)
        require(sha256(original) == digest, "Original media changed")
        view.report.update(passed=True, original=digest, paused=paused)
    finally:
        (options.out / "report.json").write_text(json.dumps(view.report, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp, capture_audio(os.environ, Path(temp)) as audio:
        with patch.dict(os.environ, audio.overrides):
            run_linux_check(exercise, __doc__, 960, 680)
