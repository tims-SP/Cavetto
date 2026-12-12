"""Exercise the real Linux window, host clipboard, storage and offline restart."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from contextlib import contextmanager

from libraries import process, wait_for


def run(binary, root, capture):
    state, library = root / "state", root / "library"
    library.mkdir()
    feed = library / "local.xml"
    feed.write_text(
        "<rss version='2.0'><channel><title>Walking routes</title>"
        "<item><title>Lantern walk</title><guid>1</guid>"
        "<description>Start at the old bridge.</description></item></channel></rss>"
    )
    selection = "The old station\n\nOn Sundays the platform becomes a market for local flowers and seeds."

    def read(name):
        path = next(state.rglob(name), None)
        return json.loads(path.read_bytes()) if path else {}

    def clips():
        return read("board.json").get("items", [])

    def outcomes():
        return [json.loads(p.read_bytes())["snapshot"]["status"]
                for p in (state / "tasks").glob("*.json")]

    def x(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True)

    def enter(text):
        x("key", "ctrl+a")
        x("type", "--delay", 22, text)

    @contextmanager
    def window(*args):
        with process([binary, state, library, *args]) as child:
            def find():
                if child.poll() is not None:
                    raise RuntimeError(f"desktop exited with {child.returncode}")
                return subprocess.run(
                    ["xdotool", "search", "--onlyvisible", "--pid", str(child.pid), "--name", "Cavetto"],
                    capture_output=True, text=True,
                ).stdout.strip().splitlines()[:1]

            handle = wait_for(find, "no visible Cavetto desktop")[0]
            x("windowfocus", handle)
            time.sleep(1.1)

            def click(left, top):
                x("mousemove", "--window", handle, left, top, "click", "1")
                time.sleep(0.28)

            yield click, handle

    with window("feeds") as (click, handle):
        click(268, 273)
        click(605, 271)
        click(495, 271)
        wait_for(clips, "stage article")
        assert clips()[0]["content"]["Article"]["text"] == selection
        assert len(read("subscriptions.json")["saved"]) == 1
        click(1006, 30)
        click(877, 726)
        enter("saved.txt")
        click(874, 770)
        saved = library / "saved.txt"
        wait_for(saved.exists, "board delivery")
        assert saved.read_text() == selection
        receipt = {"Succeeded": {"name": saved.name, "bytes": len(saved.read_bytes()),
                                 "sha256": hashlib.sha256(saved.read_bytes()).hexdigest()}}
        wait_for(lambda: receipt in outcomes(), "missing terminal save receipt")
        if capture:
            subprocess.run(["import", "-window", handle, capture], check=True)
        saved.write_text("external change")
        click(874, 770)
        wait_for(lambda: {"Failed": "Conflict"} in outcomes(), "no conflict")
        assert saved.read_text() == "external change"
        click(1014, 769)
        assert clips()[0]["pinned"]
        click(902, 721)
        enter("share.board.json")
        click(1125, 728)
        sync = library / "share.board.json"
        wait_for(sync.exists, "no sync snapshot")
        assert json.loads(sync.read_bytes()) == [selection]
        click(883, 727)
        enter("during-capture.txt")
        click(853, 122)
        click(889, 79)
        enter("visible record")
        x("key", "ctrl+a", "ctrl+c")
        wait_for(lambda: clips()[0]["origin"] == "Clipboard", "capture failed")
        assert clips()[0]["content"]["Text"] == "visible record"
        # The incoming clipping must not hijack a pending save or clear the
        # draft currently being edited.
        click(870, 770)
        draft = library / "during-capture.txt"
        wait_for(draft.exists, "capture replaced the custom filename")
        assert draft.read_text() == selection
        click(1084, 82)
        assert clips()[0]["origin"] == "Note"
        assert clips()[0]["content"]["Text"] == "visible record"
        click(1000, 30)
        click(250, 84)
        enter("local.xml")
        x("key", "ctrl+a", "ctrl+c", "Return")
        wait_for(lambda: "local.xml" in read("subscriptions.json")["sources"], "no subscription")
        time.sleep(1.1)
        assert len(clips()) == 2, "hidden clipboard recording"
        click(80, 134)
        click(1084, 32)
        wait_for(lambda: read("shell.json").get("skin") == "Rows", "no committed tabs")
        assert read("last.json") == "board"
        assert state.stat().st_mode & 0o077 == 0

    # The new process restores the board and merges portable text without
    # duplicating the article already pinned in the local history.
    feed.unlink()
    sync.write_text(json.dumps(["incoming text", selection]))
    with window() as (click, _):
        click(495, 727)
        enter(sync.name)
        click(1121, 726)
        wait_for(lambda: clips()[0]["origin"] == "Sync", "no restored board or sync")
        assert len(clips()) == 3
        click(860, 31)
        assert read("last.json") == "feeds"
        click(192, 91)
        assert read("last.json") == "board"
        click(1158, 31)
        wait_for(lambda: not read("shell.json"), "reset retained a shell preference")
        click(68, 92)
        click(251, 168)
        enter("Lantern walk")
        click(498, 271)
        wait_for(lambda: "old bridge" in clips()[0]["content"].get("Article", {}).get("text", ""),
                 "offline article unavailable")
    print("GPUI workspace, receipts, sync, clipboard privacy, layout and offline restart passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--capture", type=Path)
    args = parser.parse_args()
    os.environ.pop("WAYLAND_DISPLAY", None)
    with tempfile.TemporaryDirectory() as directory:
        with process(["Xvfb", "-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "1440x960x24"],
                     stdout=subprocess.PIPE, text=True) as server:
            os.environ["DISPLAY"] = ":" + server.stdout.readline().strip()
            run(args.binary.resolve(), Path(directory), args.capture)
