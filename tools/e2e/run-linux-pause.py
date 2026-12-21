#!/usr/bin/env python3
"""Single-click pause during changing subtitles in a real Linux Rune window.

Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
Use the same arguments as run-linux-media.py. Mutations arrive faster than
the clock update. The first missed click fails the run without a retry.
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
from project_sdk import require, sha256, until

media = importlib.import_module("run-linux-media")


def rapid_track():
    def stamp(ms):
        minutes, rest = divmod(ms, 60000)
        seconds, millis = divmod(rest, 1000)
        return f"00:{minutes:02d}:{seconds:02d},{millis:03d}"

    # Alternate a short cue, three lines and a gap. Never emit an empty cue.
    cues = []
    duration = len(media.MARKERS) * 10000
    for index, start in enumerate(range(0, duration, 750)):
        if index % 3 == 2:
            continue
        n = len(cues) + 1
        text = f"第{n}条 字幕"
        if index % 3:
            text += "\n第二行\nThird line"
        cues.append(f"{n}\n{stamp(start)} --> {stamp(min(start + 750, duration))}\n{text}")
    return "\n\n".join(cues) + "\n"


def pause_sample(view, lines):
    # Wait before clicking, never retry input. Never attribute a cue from
    # another revision to the button we are about to click.
    # Query the subtree once. Two independent CLI round trips can straddle
    # every clock tick on a busy host, even while the button stays still.
    query = view.cli("query", "--id", "video-desk")
    if not query["boundsConsistent"]:
        return None
    nodes = list(query["matches"])
    buttons, matches = [], []
    while nodes:
        node = nodes.pop()
        if node["id"] == "video-pause":
            buttons.append(node)
        elif node["id"] == "video-caption-text":
            matches.append(node)
        nodes.extend(node["children"])
    require(len(matches) <= 1 and len(buttons) <= 1, "Ambiguous video controls")
    if not buttons:
        return None
    cue = matches[0]["name"] if matches else None
    if matches:
        require(cue and cue.startswith("第") and "条 字幕" in cue, "Unexpected subtitle")
    if lines is not None and (len(cue.splitlines()) if cue else 0) != lines:
        return None
    return buttons[0], query["sceneRevision"], cue


def exercise(view):
    start_playlist(view)
    view.click("video-subtitle", "video-subtitle-state", "Subtitles loaded")
    cycles = view.report["cycles"] = []
    for index in range(10):
        view.play(f"play-{index}", from_pause=index > 0)
        # Read the caption to exercise all three stages. Input always goes
        # to the real window once, without replaying a command via the CLI.
        lines = (1, 3, 0)[index] if index < 3 else None
        button, revision, cue = until(lambda: pause_sample(view, lines),
                                      f"consistent caption and Pause geometry ({lines} lines)", timeout=12)
        x, y, width, height = view.bounds(button)
        point = [x + width // 2, y + height // 2]
        require(width > 0 and height > 0 and 0 < point[0] < view.client[0]
                and 0 < point[1] < view.client[1], "Pause outside the visible window")
        cycle = dict(revision=revision, point=point, cueRevision=revision, cue=cue)
        cycles.append(cycle)
        start = time.monotonic()
        view.window.click(*point)
        while True:
            state = view.cli("query", "--id", "video-position")
            items = state["matches"]
            elapsed = time.monotonic() - start
            require(elapsed < 4, "A single Pause click did not stop playback within four seconds")
            if (state["boundsConsistent"] and state["sceneRevision"] > revision and len(items) == 1
                    and "Paused" in items[0].get("name", "")):
                break
        cycle.update(elapsed=elapsed, position=view.seconds(items[0]))
        view.report["clicks"].append(dict(id="video-pause", point=point, before=revision,
                                          committed=state["sceneRevision"], observed="video-position"))
        require(point == cycles[0]["point"], "Caption replacement moved the Pause button")
        print(f"Paused once at {cycle['position']}s after {elapsed:.3f}s", flush=True)


def main():
    def drive(options, env, *, host, cli, storage, **_):
        view = media.NativeMedia(options, env, host, cli, storage, audio)
        originals = media.seed(storage)
        path = storage / "captions.srt"
        path.write_text(rapid_track(), encoding="utf-8")
        originals[path.name] = sha256(path)
        view.report["fixtures"] = originals
        try:
            with view.session():
                exercise(view)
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
