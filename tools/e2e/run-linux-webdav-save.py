#!/usr/bin/env python3
"""Check that configuring an endpoint alone never authorizes a Files save (#58).

Spec: FTR-ECO-003. Only the negative boundary and local controls can be
exercised without an authorized destination. Never supply account credentials.
"""
import argparse
from contextlib import contextmanager
import hashlib
import importlib
import json
import os
from pathlib import Path
import select
import socket
import tempfile

from manager_x11 import running
from project_sdk import require, sha256
from project_x11 import X11, desktop, desktop_env

feeds = importlib.import_module("run-linux-feeds")
SCOPE = "WebDAV is unavailable for this save"


def check(args, root, session, listener, report):
    profile = root / "profile"
    source = root / "sample.xml"
    source.write_text(feeds.rss(feeds.TITLE), encoding="utf-8")
    content = f"{feeds.TITLE}\n\n{feeds.BODY}\n".encode()
    digest = hashlib.sha256(content).hexdigest()
    home = profile / "apps/foundation"
    saved = home / "Documents" / f"article-{digest[:16]}.txt"
    page = feeds.Reader(args, root, session, report)
    child = desktop_env(session)
    child["CAVETTO_WEBDAV_URL"] = f"http://127.0.0.1:{listener.getsockname()[1]}/dav/"

    def exports():
        return [path for name in ("Documents", "Archive") for path in (home / name).glob("*")]

    @contextmanager
    def launch(phase):
        with running([args.desktop, "--data-dir", profile, "--feed", source], root, child) as process:
            page.window = X11(session, process.pid)
            yield
            page.window.close()
            require(process.wait(30) == 0, "Desktop failed to exit cleanly")
        report["cleanExits"].append(phase)
        # Never accept a connection. Even a peer that closed before this
        # checkpoint leaves its connection pending in the listen queue.
        require(not select.select([listener], [], [], 0)[0], "Contacted an ungranted endpoint")
        report["noContact"].append(phase)

    with launch("cancel"):
        page.click("home", "Reader", "Cavetto", "Canvas")
        page.click("reader", "Add to board", feeds.TITLE, feeds.BODY)
        page.click("board", "Save as", feeds.TITLE, "Staging board")
        page.click("picker", "Cancel", feeds.TITLE, SCOPE, "Archive", "No saved files yet")
        page.frame("cancelled", "Save cancelled", "Staging board", feeds.TITLE)
    require(not exports(), "Cancelled picker left an export")

    with launch("confirm-local"):
        page.click("restart", "Reader", "Cavetto", "Canvas")
        page.click("session", "Board", feeds.TITLE, feeds.BODY)
        page.click("reference", "Save as", feeds.TITLE, "Staging board")
        require(not exports(), "Export before confirmation")
        page.click("local", "Documents", feeds.TITLE, SCOPE, "Archive", "No saved files yet")
        page.frame("verified", "Verified", "Show receipt")
    require(exports() == [saved] and saved.resolve() == saved and saved.read_bytes() == content,
            "Expected exactly the confirmed local export")
    report["localSha256"] = digest

    # Change only the synthetic export. Recovery must not write it back or
    # fall back to the configured endpoint, even on a fresh explicit attempt.
    edited = b"Independent local edit\n"
    saved.write_bytes(edited)
    before = saved.stat()
    with launch("local-conflict"):
        page.click("reopen", "Files", "Cavetto", "Canvas")
        page.click("unknown", "Board", "Save unconfirmed", "Check the destination before retrying")
        require(saved.read_bytes() == edited, "Restart replayed the save")
        page.click("retry", "Save as", feeds.TITLE, "Staging board")
        page.click("destination", "Documents", feeds.TITLE, SCOPE, "Archive")
        page.frame("conflict", "This file already exists", "Choose a different folder")
    after = saved.stat()
    require(exports() == [saved] and saved.read_bytes() == edited and before.st_ino == after.st_ino
            and before.st_mtime_ns == after.st_mtime_ns, "Conflict rewrote or duplicated the local edit")
    report["preservedSha256"] = sha256(saved)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.desktop = args.desktop.resolve(strict=True)
    args.out.mkdir(parents=True)
    report = {"desktop": sha256(args.desktop), "frames": [], "cleanExits": [], "noContact": [],
              "authorizedWebDAV": "not exercised: no remote grant or destination"}
    try:
        with tempfile.TemporaryDirectory() as folder, socket.socket() as listener:
            root = Path(folder).resolve()
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            with desktop(root, dict(os.environ, OMP_THREAD_LIMIT="1")) as session:
                check(args, root, session, listener, report)
        report["ungrantedEndpointPassed"] = True
    finally:
        (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
