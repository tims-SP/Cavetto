"""Repeat the Linux 0316 transport check against the 37bccbb test driver.

Run with PYTHONPATH pointing at that checkout's tools/e2e. Only XTEST sends
input. The CLI reports painted controls, decoder status and event receipts.
"""
import importlib
import json
import os
from pathlib import Path
import tempfile
import time
from unittest.mock import patch

from audio_probe import capture_audio
from foundation_x11 import run_linux_check
from media_scenario import start_playlist
from project_sdk import require

media = importlib.import_module("run-linux-media")


def pause_once(view, note):
    def status():
        telemetry = view.cli("status")["telemetry"]
        note("stats", {name: telemetry[name] for name in (
            "frame_seq", "js_dispatch_seq", "failed_dispatches", "stale_dispatches",
            "failed_publishes", "last_paint_gap_us", "js_queue", "failed_timer_polls")})

    def query(name):
        response = view.cli("query", "--id", name)
        item = next(iter(response["matches"]), {})
        note(name, {"name": item.get("name"), "bounds": item.get("bounds"),
                    "rev": response["sceneRevision"], "consistent": response["boundsConsistent"]})
        return item.get("name", "")

    status()
    query("video-position")
    button, revision = view.node("video-pause")
    x, y, width, height = view.bounds(button)
    point = [x + width // 2, y + height // 2]
    require(width > 0 and height > 0 and 0 < point[0] < view.client[0]
            and 0 < point[1] < view.client[1], "Invisible Pause button")
    note("before-click", {"bounds": [x, y, width, height], "rev": revision})
    view.window.click(*point)
    note("after-click", view.window.command("getmouselocation", "--shell").splitlines()[:2])
    status()
    deadline = time.monotonic() + 4
    while "Paused" not in query("video-position"):
        query("video-pause")
        status()
        require(time.monotonic() < deadline, "A single Pause click did not stop playback")
    status()
    _, committed = view.node("video-position", "Paused", revision + 1)
    view.report["clicks"].append(dict(id="video-pause", point=point, before=revision,
                                      committed=committed, observed="video-position"))


def main():
    def drive(options, env, *, host, cli, storage, **_):
        view = media.NativeMedia(options, env, host, cli, storage, audio)
        timeline = view.report["timeline"] = []

        def note(kind, data):
            timeline.append(dict(time=round(time.monotonic() - start, 4), kind=kind, data=data))

        view.report["fixtures"] = media.seed(storage)
        try:
            with view.session():
                start_playlist(view)
                view.click("video-subtitle", "video-subtitle-state", "Subtitles loaded")
                start = time.monotonic()
                for index in range(10):
                    note("cycle", index)
                    view.play(f"play-{index}", from_pause=index > 0)
                    pause_once(view, note)
        except Exception:
            (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
            raise
        (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
        print("LINUX_PAUSE_CYCLES_PASS", len(view.report["clicks"]))

    with tempfile.TemporaryDirectory(prefix="pause-") as temp, capture_audio(os.environ, Path(temp)) as audio:
        with patch.dict(os.environ, audio.overrides):
            run_linux_check(drive, __doc__, 1152, 1050)


if __name__ == "__main__":
    main()
