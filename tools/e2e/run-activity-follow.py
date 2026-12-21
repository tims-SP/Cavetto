#!/usr/bin/env python3
"""Run from the checkout with release Foundation JS, a debug desktop Host and an isolated X server."""
import argparse
import hashlib
import importlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

from dev_credentials import control_env, control_failure
from foundation_task import hold_writer

foundation = importlib.import_module("run-foundation-cli")
native_click = importlib.import_module("run-foundation-load").native_click


def run(args, root):
    env = control_env()
    env["DISPLAY"] = args.isolated_display
    storage = root / "apps" / "foundation"
    args.out.mkdir(parents=True, exist_ok=False)
    for boot in range(5 if args.conflict else 3):
        ready = root / f"ready-{boot}.json"
        epoch = None

        def cli(*command):
            lease = ["--lease-epoch", str(epoch)] if epoch else []
            result = subprocess.run([args.cli, "--ready-file", ready, *lease, *command],
                                    capture_output=True, text=True, timeout=30, env=env)
            if result.returncode:
                raise control_failure(command[0], result)
            return json.loads(result.stdout)["data"]

        def query(name):
            data = cli("query", "--id", name)
            if data["boundsConsistent"] and len(data["matches"]) == 1:
                return data["matches"][0]

        def node(name):
            return foundation.until(lambda: query(name), 12)

        def click(name):
            node(name)
            outcome = cli("act", name, "--action", "click")["outcome"]
            assert outcome["routedPublicId"] == name and outcome["route"] == "host_input"
            assert outcome["listenerInvoked"] and outcome["sceneCommitted"]

        def capture(name):
            path = args.out / (name + ".png")
            data = cli("capture", "--out", path)
            raw = path.read_bytes()
            assert len(raw) > 2000 and hashlib.sha256(raw).hexdigest() == data["artifact"]["sha256"]

        command = [args.host, "--feed", "apps/foundation/welcome.xml", "--framework", "foundation",
                   "--profile", "release", "--bundle", "dist/shell.js", "--listen", "127.0.0.1:0",
                   "--ready-file", ready, "--data-dir", root, "--width", "1100", "--height", "870"]
        with foundation.running(command, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as host:
            foundation.until(lambda: ready.exists() or host.poll() is not None, 30)
            assert ready.exists()
            epoch = cli("acquire", "--role", "controller")["lease_epoch"]
            engine = cli("engine", "--expect", "spidermonkey")
            assert engine["backend"] == "rune" and engine["execution_mode"] == "native-window"
            print("Native Rune + SpiderMonkey", host.pid, "boot", boot, flush=True)
            if not boot:
                click("nav-reader")
                click("collect")
                click("nav-board")
                click("save-as")
                with hold_writer(storage, None, None):
                    click("save-documents")
                    task = json.loads(node("file-task")["value"])
                    assert task["phase"] == "waiting"
                    label = task["id"][:8]
                    click("nav-activity")
                    button = node("activity-follow-" + label)
                    tree = subprocess.check_output(["xwininfo", "-root", "-tree"], env=env, text=True)
                    windows = re.findall(r"^\s+(0x[0-9a-f]+) ", tree, re.MULTILINE)
                    visible = []
                    for window in windows:
                        stats = subprocess.check_output(["xwininfo", "-id", window], env=env, text=True)
                        if "Map State: IsViewable" in stats:
                            visible.append(window)
                    actual = re.search(r'(0x[0-9a-f]+) "Cavetto": .*1100x870\+0\+0', tree)
                    if not actual or visible != [actual[1]]:
                        raise RuntimeError(f"Expected only the test window on the isolated X display, got {len(visible)}")
                    native_click(args.isolated_display, button["bounds"])
                    selected = node("activity-watch-selected")["name"]
                    assert selected == f"Following · {label} · Waiting for the library", selected
                    capture("following")
                    print("XTest row selection", selected, flush=True)
                    click("activity-open-files")
                receipt = foundation.until(lambda: query("file-receipt"))
                saved = json.loads(receipt["value"])
                assert saved["status"] == "saved"
                file = storage / saved["file"]
                assert file.parent == storage / "Documents"
                original = file.read_bytes()
                modified = file.stat().st_mtime_ns
                assert hashlib.sha256(original).hexdigest() == saved["sha256"]
            elif boot <= 2:
                click("nav-activity")
                status = "activity-watch-update" if boot == 1 else "activity-watch-selected"
                line = node(status)["name"]
                assert line == ("Save updated" if boot == 1 else "Selected") + f" · {label} · Saved", line
                assert node("activity-count")["name"] == "1 task"
                assert node("activity-follow-" + label)["name"] == "Selected"
                if boot == 2:
                    assert not query("activity-watch-update")
                capture("update" if boot == 1 else "history")
                print("Reopened", line, flush=True)
                assert list(file.parent.iterdir()) == [file]
                assert file.read_bytes() == original and file.stat().st_mtime_ns == modified
            if not args.conflict or boot < 2:
                continue
            if boot == 2:
                click("activity-open-files")
                click("nav-board")
                click("save-as")
                with hold_writer(storage, None, None):
                    click("save-documents")
                    waiting = json.loads(node("file-task")["value"])
                    assert waiting["phase"] == "waiting" and waiting["id"] != task["id"]
                    conflict = waiting["id"][:8]
                    # A second Save as while busy must reopen the same task.
                    click("nav-board")
                    click("save-as")
                    assert json.loads(node("file-task")["value"])["id"] == waiting["id"]
                    click("nav-activity")
                    click("activity-follow-" + conflict)
                    assert not query("activity-review-board")
                    assert node("activity-count")["name"] == "2 tasks"
                assert node("activity-watch-update")["name"] == f"Save updated · {conflict} · Name already in use"
                node("activity-review-board")
                capture("conflict")
                click("activity-review-board")
                assert node("board-title")["name"] == "Save a story for later"
                assert not query("picker-title")
                click("save-as")
                click("save-cancel")
                click("nav-activity")
                assert node("activity-count")["name"] == "2 tasks"
                assert not query("activity-review-board")
                assert not (storage / "Archive" / file.name).exists()
                print("Busy selection reused the task. Conflict and cancelled review left two rows.", flush=True)
            else:
                click("nav-activity")
                assert node("activity-watch-selected")["name"] == f"Selected · {conflict} · Name already in use"
                assert not query("activity-watch-update")
                if boot == 3:
                    assert node("activity-count")["name"] == "2 tasks"
                    click("activity-review-board")
                    click("save-as")
                    node("save-archive")
                    assert not (storage / "Archive" / file.name).exists()
                    click("save-archive")
                    retry = json.loads(node("file-receipt")["value"])
                    assert retry["status"] == "saved" and retry["sha256"] == saved["sha256"]
                    copy = storage / retry["file"]
                    assert copy == storage / "Archive" / file.name
                    copied = copy.stat().st_mtime_ns
                    print("Board opened a fresh request. Only Archive confirmation created a copy.", flush=True)
                else:
                    assert node("activity-count")["name"] == "3 tasks"
                    assert not query("activity-review-board")
                    assert list(copy.parent.iterdir()) == [copy]
                    assert copy.read_bytes() == original and copy.stat().st_mtime_ns == copied
                    capture("reopened-review")
                    print("Reopen retained conflict history without offering a stale retry.", flush=True)
            assert list(file.parent.iterdir()) == [file]
            assert file.read_bytes() == original and file.stat().st_mtime_ns == modified
    print("Activity passed, one initial save, one missed update, retained history, unchanged original", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", default="target/debug/cavetto-dev-host")
    parser.add_argument("--cli", default="target/debug/cavetto-dev")
    parser.add_argument("--isolated-display", required=True)
    parser.add_argument("--conflict", action="store_true", help="also exercise conflict, cancel and explicit retry")
    parser.add_argument("--out", type=Path, required=True)
    with tempfile.TemporaryDirectory(prefix="cavetto-activity-") as profile:
        run(parser.parse_args(), Path(profile))
