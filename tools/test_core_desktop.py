#!/usr/bin/env python3
"""Exercise the trusted Reading desk with Rune, X11 input and actual filesystem receipts.

Build first with cargo build --locked -p cavetto-dev-host --example core_desktop.
Pass an optional binary path and --out DIR to retain screenshots and a report.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from xml.etree import ElementTree

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parents[1]
FEED = ROOT / "apps/foundation/feed.xml"
sys.path.insert(0, str(ROOT / "tools/e2e"))
from project_sdk import require, sha256, until
from project_x11 import X11, desktop


@contextmanager
def process(binary, state, files, env, trace):
    with trace.open("wb") as output:
        child = subprocess.Popen(
            [binary, "--trace-layout", FEED, state, files], env=env, stdout=output,
        )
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


class Window:
    """The read-only layout trace locates controls. It never injects input."""

    def __init__(self, child, env, trace, actions):
        self.child = child
        self.trace = trace
        self.actions = actions
        self.last = {"frame": 0, "revision": 0, "generation": 0, "controls": {}}
        self.wait(lambda c: "layout" in c, "first painted frame")
        self.x11 = X11(env, child.pid)

    def sample(self):
        require(self.child.poll() is None, "Reading desk exited during interaction")
        lines = self.trace.read_bytes().split(b"\n")[:-1]
        for line in reversed(lines):
            if not line.startswith(b"{"):
                continue
            frame = json.loads(line)
            if "controls" in frame:
                self.last = frame
                break
        return self.last

    def wait(self, predicate, reason, after=0):
        def painted():
            frame = self.sample()
            if frame["revision"] > after and predicate(frame["controls"]):
                return frame
        return until(painted, reason, timeout=30)

    def click(self, control, *, disabled=False, expect_draw=True):
        before = self.wait(lambda c: control in c and c[control]["disabled"] == disabled,
                           f"{control} visible with disabled={disabled}")
        x, y, w, h = before["controls"][control]["bounds"]
        require(w > 0 and h > 0 and x >= 0 and y >= 0, f"invalid bounds for {control}")
        self.x11.click(x + w / 2, y + h / 2)
        self.actions.append({"control": control, "frame": before["frame"],
                             "generation": before["generation"], "disabled": disabled})
        if expect_draw:
            frame = self.wait(lambda _: True, f"draw after {control}", after=before["revision"])
            require(frame["frame"] > before["frame"], f"stale frame after {control}")

    def filename(self, name):
        self.click("filename", expect_draw=False)
        field = self.last["controls"]["filename"]
        self.x11.type(name, delay=35)
        self.wait(lambda c: "filename" in c and c["filename"]["focused"]
                  and c["filename"]["inputEpoch"] >= field["inputEpoch"] + len(name),
                  "painted filename edits with focus", after=self.last["revision"])

    def finished(self):
        self.wait(lambda c: c.get("cavetto.files-5", {}).get("disabled")
                  and "filename" not in c, "painted terminal save state")

    def layout(self, stacked):
        frame = self.wait(lambda c: "cavetto.feed-4" in c and "cavetto.board-4" in c, "provider buttons")
        buttons = frame["controls"]
        x1, y1, *_ = buttons["cavetto.feed-4"]["bounds"]
        x2, y2, *_ = buttons["cavetto.board-4"]["bounds"]
        require((y2 > y1 + 100 and abs(x2 - x1) < 12) if stacked
                else (x2 > x1 + 100 and abs(y2 - y1) < 12), "provider arrangement mismatch")


def exercise(binary, root, evidence, env):
    state = root / "state"
    files = root / "files"
    files.mkdir()
    original = sha256(FEED)
    content = ElementTree.parse(FEED).findall("./channel/item")[1].findtext("description").encode()
    output = files / "station.txt"
    shell = state / "presentation/shell.json"
    actions = []

    def reports():
        return [json.loads(p.read_bytes())["snapshot"]["status"] for p in (state / "tasks").glob("*.json")]

    def receipt(name):
        return {"Succeeded": {"name": name, "bytes": len(content),
                              "sha256": hashlib.sha256(content).hexdigest()}}

    def saved(path):
        until(lambda: receipt(path.name) in reports(), f"matching receipt for {path.name}")
        require(path.read_bytes() == content, f"incorrect bytes in {path.name}")

    for launch in range(2):
        trace = evidence / f"layout-{launch}.jsonl"
        with process(binary, state, files, env, trace) as app:
            window = Window(app, env, trace, actions)
            if launch == 0:
                window.layout(False)
                require(not shell.exists(), "initial layout unexpectedly persisted a choice")
                first = window.x11.screenshot(evidence / "initial.png")
                window.click("cavetto.feed-5")
                window.click("cavetto.feed-4")
                window.click("cavetto.board-4")
                window.filename(output.name)
                window.click("cavetto.files-4")
                saved(output)
                window.finished()
                output.write_bytes(b"edited")
                window.click("cavetto.board-4")
                window.click("cavetto.files-4")
                until(lambda: {"Failed": "Conflict"} in reports(), "missing save conflict")
                window.finished()
                require(output.read_bytes() == b"edited", "conflict overwrote existing content")
                window.click("layout")
                window.layout(True)
                require(json.loads(shell.read_bytes())["skin"] == "rows", "layout not stored")
                stacked = window.x11.screenshot(evidence / "stacked.png")
                with Image.open(first) as a, Image.open(stacked) as b:
                    diff = ImageChops.difference(a.convert("RGB"), b.convert("RGB"))
                    require(diff.getbbox() is not None, "layout switch had no visible effect")
                # Simulate process loss. The second launch must restore both
                # the independent Board selection and the saved Shell layout.
                app.kill()
                app.wait(timeout=10)
            else:
                window.layout(True)
                window.x11.screenshot(evidence / "restored.png")
                window.click("cavetto.board-4")
                window.click("cavetto.files-4")
                saved(files / "article.txt")
                window.finished()
                window.click("reset")
                window.layout(False)
                require(not shell.exists(), "reset left a saved layout")
                window.click("cavetto.board-4")
                window.filename("retry.txt")
                window.click("cavetto.files-5")
                window.click("cavetto.files-4", disabled=True, expect_draw=False)
                retry = files / "retry.txt"
                require(len(reports()) == 3 and not retry.exists(), "dismissal started a task")
                window.click("cavetto.board-4")
                window.click("cavetto.files-4")
                saved(retry)
                window.finished()
                require(len(reports()) == 4, "unexpected extra save")
                window.x11.screenshot(evidence / "saved.png")
                window.x11.close()
                require(app.wait(timeout=20) == 0, "unclean window shutdown")

        geometry = trace.read_bytes()
        for private in (str(root).encode(), b"station.txt", b"retry.txt", content):
            require(private not in geometry, "layout diagnostics leaked user information")
    require(sha256(FEED) == original and output.read_bytes() == b"edited", "source or edited file changed")
    report = {"binary_sha256": sha256(binary), "feed_sha256": original, "launches": 2,
              "input": "X11 XTEST", "actions": actions, "task_statuses": reports()}
    (evidence / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="?", type=Path, default=ROOT / "target/debug/examples/core_desktop")
    parser.add_argument("--out", type=Path)
    options = parser.parse_args()
    binary = options.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="cavetto-desk-") as temporary:
        root = Path(temporary)
        evidence = options.out or root / "reports"
        evidence.mkdir(parents=True, exist_ok=True)
        require(not any(evidence.iterdir()), "use a new evidence directory")
        with desktop(root, os.environ) as env:
            exercise(binary, root, evidence, env)
    print("Reading desk passed · real X11 input, receipts, conflict, restart and reset")


if __name__ == "__main__":
    main()
