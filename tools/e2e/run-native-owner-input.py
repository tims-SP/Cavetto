#!/usr/bin/env python3
"""Verify one consumed SDK click against a real Native Rune window frame."""

import argparse
from importlib import import_module
from pathlib import Path
import tempfile

from project_sdk import require
from project_x11 import desktop


def exercise(project):
    project.status("No saved note")
    epoch = project.control("acquire", "--role", "controller")["lease_epoch"]

    def control(*args):
        return project.control("--lease-epoch", str(epoch), *args)

    recording_id = control("record", "start", "org.example.notes")["recording"]["recording_id"]

    # Neither the status label nor the keyboard edit is a recordable click.
    project.click("note-status")
    project.click("note-input")
    project.window.type("x")
    project.value("x")
    project.status("Unsaved changes")
    project.click("save-note")
    project.status("Saved")

    # status() waits for a coherent rendered node, so capture only once.
    frame = control("capture", "--mode", "window", "--out", str(project.output / "owner-input-consumed.png"))
    require(frame["captureSource"] == "window_frame", "expected a Native window frame")
    link = frame["recordingStep"]
    require(link is not None and link["recording_id"] == recording_id and link["rec_seq"] == 1,
            "the painted Scene did not match the first consumed click")

    control("record", "stop")
    recording = control("record", "inspect", recording_id)
    entries = recording["entries"]
    require(len(entries) == 1, "the exercise must produce one recorded input")
    entry = entries[0]
    require(entry["origin_actor"] == "user" and entry["expected_scene_rev"] == link["scene_revision"],
            "the Native owner turn and the real painted Scene differ")
    require(any(event["event_type"] == "click" and event.get("public_id") == "save-note"
                for event in entry["payload"]["events"]), "the recorded input missed the Save button")
    require(len(recording["manifest"]["capture_links_v1"]) == 1,
            "the exercise must produce one associated frame")
    project.record("native-owner-input-passed", scene_revision=link["scene_revision"],
                   recording_steps=len(entries), capture_source=frame["captureSource"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, required=True, help="same-revision SDK archive")
    parser.add_argument("--dev-home", type=Path, required=True, help="same-revision development kit")
    parser.add_argument("--out", type=Path, required=True, help="new private evidence directory")
    parser.set_defaults(offline=True, ime=False)
    args = parser.parse_args()
    args.out.mkdir(mode=0o700, exist_ok=False)

    with tempfile.TemporaryDirectory(prefix="cavetto-owner-input-", dir=args.out.parent) as scratch:
        project = import_module("run-native-project").NativeNotes(args, Path(scratch))
        with desktop(project.temp, project.env) as env:
            project.env = env
            with project.start("owner-input", scale=1, watch=False):
                exercise(project)


if __name__ == "__main__":
    main()
