#!/usr/bin/env python3
"""Verify one consumed SDK click against a real Native Rune window frame."""

import argparse
from importlib import import_module
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace

from dev_credentials import control_env
from project_sdk import project_artifact, require, until
from project_x11 import X11, desktop


READING_DESK_ID = "org.example.reading-desk-ts"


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
    project.record("native-owner-input-passed", **capture_consumed_click(
        control, project.output, recording_id, "save-note"))


def capture_consumed_click(control, output, recording_id, target_id):
    frame = control("capture", "--mode", "window", "--out", str(output / "owner-input-consumed.png"))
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
    require(any(event["event_type"] == "click" and event.get("public_id") == target_id
                for event in entry["payload"]["events"]), f"the recorded input missed {target_id}")
    require(len(recording["manifest"]["capture_links_v1"]) == 1,
            "the exercise must produce one associated frame")
    return dict(scene_revision=link["scene_revision"], recording_steps=len(entries),
                capture_source=frame["captureSource"])


def painted_node(control, public_id):
    def observation():
        view = control("query", "--id", public_id)
        if (view["boundsConsistent"] and view["sceneRevision"] == view["renderedSceneRevision"]
                and len(view["matches"]) == 1):
            return view["matches"][0], view["renderedSceneRevision"]

    return until(observation, "painted " + public_id)


def click_window_node(window, node):
    bounds = node["bounds"]
    require(bounds["coordinateSpace"] == "window-logical" and bounds["scaleFactor"] > 0
            and bounds["width"] > 0 and bounds["height"] > 0, "expected a visible Native target")
    window.click((bounds["x"] + bounds["width"] / 2) * bounds["scaleFactor"],
                 (bounds["y"] + bounds["height"] / 2) * bounds["scaleFactor"])


def exercise_reading_desk(control, window, output):
    painted_node(control, "desk-columns")
    reset, _ = painted_node(control, "reset")
    layout, _ = painted_node(control, "layout")
    require(reset["states"]["enabled"] is False and layout["states"]["enabled"] is True,
            "expected initial columns with Reset disabled and Layout enabled")
    recording_id = control("record", "start", READING_DESK_ID)["recording"]["recording_id"]

    click_window_node(window, reset)
    _, columns_revision = painted_node(control, "desk-columns")
    layout, _ = painted_node(control, "layout")
    click_window_node(window, layout)
    _, rows_revision = painted_node(control, "desk-rows")
    require(rows_revision > columns_revision, "layout did not paint a new Scene")

    result = capture_consumed_click(control, output, recording_id, "layout")
    require(result["scene_revision"] == rows_revision, "recorded click did not paint the stacked layout")
    return result


def run_reading_desk(args, temp):
    root = args.reading_desk.resolve(strict=True)
    bundle = root / "dist/app.debug.js"
    project = SimpleNamespace(root=root, source=root / "src/main.tsx", bundle=bundle)
    artifact = project_artifact(project, "debug", READING_DESK_ID, guide=True)
    home = args.dev_home.resolve(strict=True)
    host = import_module("run-linux-debugger").host
    run_cli = import_module("run-xvfb-e2e").run_cli

    with desktop(temp, control_env()) as session:
        with host(home / "bin/cavetto-dev-host", bundle, temp, session) as (process, endpoint, key):
            cli = home / "bin/cavetto-dev"
            target = run_cli(cli, endpoint, key, None, "engine", "--expect", "spidermonkey")["data"]
            epoch = run_cli(cli, endpoint, key, None, "acquire", "--role", "controller")["data"]["lease_epoch"]

            def control(*arguments):
                return run_cli(cli, endpoint, key, epoch, *arguments)["data"]

            require(control("cap", "list").get("project") == {
                "app_id": READING_DESK_ID, "code_revision": artifact["revision"], "declared": ["storage.app"],
            }, "wrong active Reading Desk bundle")
            result = exercise_reading_desk(control, X11(session, process.pid), args.out)
            summary = dict(application=READING_DESK_ID, engine=target["engine_version"], **artifact, **result)
            (args.out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
            print(json.dumps(summary))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    inputs = parser.add_mutually_exclusive_group(required=True)
    inputs.add_argument("--sdk", type=Path, help="same-revision SDK archive for the Notes exercise")
    inputs.add_argument("--reading-desk", type=Path, help="Reading Desk project with its existing debug build")
    parser.add_argument("--dev-home", type=Path, required=True, help="same-revision development kit")
    parser.add_argument("--out", type=Path, required=True, help="new private evidence directory")
    parser.set_defaults(offline=True, ime=False)
    args = parser.parse_args()
    args.out = args.out.resolve()
    args.out.mkdir(mode=0o700, exist_ok=False)

    with tempfile.TemporaryDirectory(prefix="cavetto-owner-input-", dir=args.out.parent) as scratch:
        if args.reading_desk is not None:
            run_reading_desk(args, Path(scratch))
            return
        project = import_module("run-native-project").NativeNotes(args, Path(scratch))
        with desktop(project.temp, project.env) as env:
            project.env = env
            with project.start("owner-input", scale=1, watch=False):
                exercise(project)


if __name__ == "__main__":
    main()
