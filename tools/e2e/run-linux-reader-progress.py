#!/usr/bin/env python3
"""Check Reader checkpoint recovery and unrelated Board errors in a disposable profile (FTR-ECO-003)."""
import hashlib
import json

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def drive(options, env, *, host, cli, storage, **_):
    pages = ["Northern river. " * 20, "Southern river. " * 20, "Harbour lights."]
    body = "".join(pages)
    options.feed = storage.parents[1] / "rivers.xml"
    options.feed.write_text(f"<rss><channel><item><title>Rivers</title><description>{body}</description>"
                            "</item></channel></rss>", encoding="utf-8")
    digest = hashlib.sha256(f"Rivers\n\n{body}\n".encode()).hexdigest()

    def private(app):
        return storage.parents[1] / "sandboxes" / hashlib.sha256(app.encode()).hexdigest() / "business"

    index = private("feed-reader") / "reader-session-progress.json"
    view = FoundationWindow(options, env, host, cli)

    def check(label, expected):
        status = view.node("shell-status")[0]["name"]
        view.report[label] = status
        view.snapshot(label)
        require(status == expected, f"{label}: expected {expected!r}, got {status!r}")

    try:
        with view.session():
            view.click("nav-reader", "article-body", "Northern river")
            index.mkdir()
            view.click("article-page", "article-body", "Southern river")
            check("blocked", "Could not save the reading position.")
            index.rmdir()
            view.click("article-page", "article-body", pages[2])
            require(json.loads(index.read_bytes()) == {"id": digest, "page": 2}, "Wrong checkpoint")
            check("saved", "Ready")

        # Reopen immediately after the successful third-page checkpoint, before
        # the unrelated-error test deliberately changes the saved position.
        with view.session():
            view.click("nav-reader", "article-resume")
            view.click("article-resume", "article-body", pages[2])
            require(json.loads(index.read_bytes()) == {"id": digest, "page": 2}, "Third page not restored")
            check("resumed-third", "Ready")

            # A subsequent successful write must leave a newer error alone.
            (private("staging-board") / "board.json").mkdir()
            message = view.click("collect", "shell-status", "Cannot update the board")["name"]
            view.click("article-page-prev", "article-body", "Southern river")
            require(json.loads(index.read_bytes()) == {"id": digest, "page": 1}, "Wrong final page")
            check("unrelated", message)
            require(not (index.parent / "reader-progress.json").exists(), "Changed regular feed progress")

        with view.session():
            view.click("nav-reader", "article-resume")
            view.click("article-resume", "article-body", "Southern river")
            view.snapshot("resumed")
            view.click("nav-apps", "provider-collect-revoke")
            view.click("provider-collect-revoke", "provider-collect-allow")
            view.click("nav-home", "nav-reader")
            view.click("nav-reader", "collect-blocked")
            view.click("article-page", "article-body", pages[2])
            check("revoked", "Access revoked. Previously saved copies are unchanged.")
            require(json.loads(index.read_bytes()) == {"id": digest, "page": 2}, "Progress stopped after revoke")
    finally:
        (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 760)
