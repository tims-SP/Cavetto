#!/usr/bin/env python3
"""Exercise the GPUI example on a fresh Linux Xvfb display with xdotool.

Build first with cargo build -p cavetto-gpui-host-renderer --example core_desktop.
Pass a binary path for a non-default Cargo target directory.
"""
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
FEED = ROOT / "apps/foundation/feed.xml"


@contextmanager
def process(args, **kwargs):
    child = subprocess.Popen(args, **kwargs)
    try:
        yield child
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()


def wait_for(check, reason):
    until = time.monotonic() + 15
    while time.monotonic() < until:
        result = check()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(reason)


def exercise(binary, temporary):
    state = temporary / "state"
    files = temporary / "files"
    files.mkdir()
    content = ElementTree.parse(FEED).findall("./channel/item")[1].findtext("description").encode()
    output = files / "station.txt"

    def click(x, y):
        # Window-relative logical coordinates in the example's 1100x760 layout.
        subprocess.run(["xdotool", "mousemove", "--window", window, str(x), str(y), "click", "1"],
                       check=True)
        time.sleep(0.25)

    def reports():
        return [json.loads(p.read_bytes())["snapshot"]["status"]
                for p in (state / "tasks").glob("*.json")]

    for launch in range(2):
        with process([binary, FEED, state, files]) as app:
            def find_window():
                if app.poll() is not None:
                    raise RuntimeError(f"example exited with {app.returncode}")
                return subprocess.run(
                    ["xdotool", "search", "--onlyvisible", "--name", "Cavetto"],
                    capture_output=True, text=True,
                ).stdout.strip()

            window = wait_for(find_window, "no visible Cavetto window")
            subprocess.run(["xdotool", "windowfocus", window], check=True)
            time.sleep(1)  # allow the initial software-rendered frame
            if launch == 0:
                click(173, 160)  # Next article
                click(68, 160)   # Collect
                click(458, 160)  # Choose destination
                click(838, 217)  # Provider-owned filename field
                subprocess.run(["xdotool", "type", "--delay", "35", output.name], check=True)
                click(781, 160)  # Save
                receipt = {"Succeeded": {"name": output.name, "bytes": len(content),
                                         "sha256": hashlib.sha256(content).hexdigest()}}
                wait_for(lambda: receipt in reports(), "missing or incorrect save receipt")
                if output.read_bytes() != content:
                    raise RuntimeError("saved bytes differ from selected article")
                # Simulate another editor writing after the first save.
                output.write_bytes(b"edited")
                click(458, 160)
                click(781, 160)
                wait_for(lambda: {"Failed": "Conflict"} in reports(), "missing save conflict")
                if output.read_bytes() != b"edited":
                    raise RuntimeError("conflict overwrote existing content")
                click(884, 42)  # Stack panels, then simulate process loss.
                shell = state / "presentation/shell.json"
                wait_for(lambda: json.loads(shell.read_bytes())["skin"] == "Rows", "layout not stored")
            else:
                # The row coordinates and second article only work if both
                # presentation and the independent Board reference were restored.
                click(120, 371)   # Choose destination
                click(73, 580)    # Save under the default name
                second = files / "article.txt"
                wait_for(second.exists, "restored layout or staging board did not respond")
                if second.read_bytes() != content:
                    raise RuntimeError("wrong article after restart")
                click(1020, 42)   # Host recovery restores the columns layout.
                wait_for(lambda: not (state / "presentation/shell.json").exists(), "reset failed")
                click(458, 160)
                click(838, 217)
                subprocess.run(["xdotool", "type", "--delay", "35", "retry.txt"], check=True)
                click(858, 160)   # Cancel
                click(781, 160)   # Save is no longer authorized.
                retry = files / "retry.txt"
                if len(reports()) != 3 or retry.exists():
                    raise RuntimeError("cancelled picker started a task")
                click(458, 160)   # Reopen the picker with the same filename.
                click(781, 160)
                wait_for(retry.exists, "picker not usable after recovery and cancellation")
                if retry.read_bytes() != content:
                    raise RuntimeError("wrong article after recovery")
            if app.poll() is not None:
                raise RuntimeError("desktop process exited unexpectedly")


if __name__ == "__main__":
    executable = (Path(sys.argv[1]).resolve() if len(sys.argv) > 1
                  else ROOT / "target/debug/examples/core_desktop")
    with tempfile.TemporaryDirectory() as work, process(
        ["Xvfb", "-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "1280x900x24"],
        stdout=subprocess.PIPE, text=True,
    ) as server:
        display = server.stdout.readline().strip()
        if not display.isdigit():
            raise RuntimeError("could not start private Xvfb display")
        os.environ["DISPLAY"] = f":{display}"
        os.environ.pop("WAYLAND_DISPLAY", None)
        os.environ["XDG_RUNTIME_DIR"] = work
        exercise(executable, Path(work))
    print("GPUI desktop passed · two launches, scoped input, file contents, conflict and recovery")
