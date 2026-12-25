#!/usr/bin/env python3
"""Verify Board and Reader selection across live connection changes and partial feed recovery.

Spec: FTR-ECO-003. Run with the bundled welcome feed. XTEST operates the real
Apps controls. The Dev CLI observes the scene and never approves a connection.
"""
from importlib import import_module
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.etree import ElementTree

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require, sha256

access = import_module("run-linux-connections")


def enabled(view, name, expected):
    node = view.node(name)[0]
    require(node.get("bounds") and node["states"]["enabled"] is expected, f"Unexpected state of {name}")


def absent(view, *names):
    for name in names:
        require(not view.cli("query", "--id", name)["matches"], f"Unexpected {name}")


def drive(options, env, *, host, cli, storage, read_file, **_):
    view = FoundationWindow(options, env, host, cli)
    original = options.feed
    feed = ElementTree.parse(original)
    channel = feed.find("./channel")
    first, second = channel.findall("item")
    title, other = first.findtext("title"), second.findtext("title")
    body, other_body = first.findtext("description"), second.findtext("description")
    require("story" in title and "story" not in other, "Use apps/foundation/welcome.xml")
    content = f"{title}\n\n{body}\n".encode()
    digest = hashlib.sha256(content).hexdigest()
    path = f"Documents/article-{digest[:16]}.txt"

    def preserved(stage):
        require(read_file(storage / path) == content, f"Article changed during {stage}")
        view.report.setdefault("preserved", []).append(stage)

    try:
        with view.session():
            view.click("nav-reader", "article-title", title)
            view.click("collect", "board-title", title)
            view.click("save-as", "picker-title", title)
            view.click("save-documents", "file-receipt", "Verified")
            receipt = json.loads(view.node("file-receipt")[0]["value"])
            require(receipt["file"] == path and receipt["sha256"] == digest, "Unexpected saved article")
            view.report["receipt"] = receipt
            view.click("nav-reader", "article-title", title)
            view.click("article-next", "article-title", other)
            view.click("collect", "board-title", other)
            view.click("board-next", "board-title", title)
            field = view.click("board-titles", "board-search")
            x, y, w, h = view.bounds(field)
            view.window.click(x + w // 2, y + h // 2)
            view.window.type("story")
            view.node("board-list-count", "Matches · 1")
            view.node("board-selected", title)
            view.snapshot("selected")
            view.click("nav-apps", "provider-collect-revoke")
            view.click("provider-collect-revoke", "provider-collect-allow")
            view.click("nav-board", "board-title", "Article unavailable")
            view.node("board-position", "2 / 2")
            absent(view, "board-search", "board-selected", "board-next-readable")
            enabled(view, "board-read", False)
            access.blocked(view, "save-as", "save-blocked")
            preserved("board disconnected")
            view.snapshot("hidden")
            view.click("shell-connections", "provider-collect-allow")
            access.confirm(view, "collect")
            view.click("nav-board", "board-title", title)
            view.node("board-position", "2 / 2")
            view.node("board-selected", title)
            require(not view.node("board-search")[0].get("value"), "Old title query was restored")
            enabled(view, "board-read", True)
            enabled(view, "save-as", True)
            view.snapshot("restored")
            view.click("board-read", "article-title", title)
            view.node("article-body", body)
            view.click("nav-apps", "provider-collect-revoke")
            view.click("provider-collect-revoke", "provider-collect-allow")
            view.click("nav-reader", "collect-blocked")
            view.node("article-body", body)
            access.blocked(view, "collect", "collect-blocked")
            view.snapshot("reader-off")
            view.click("shell-connections", "provider-collect-allow")
            view.click("provider-collect-allow", "provider-collect-confirm")
            view.click("provider-collect-confirm", "provider-collect-revoke")
            view.click("nav-reader", "article-title", title)
            view.node("article-body", body)
            enabled(view, "collect", True)
            absent(view, "collect-blocked")
            view.snapshot("reader-on")
            view.click("nav-board", "board-title", title)
            view.node("board-position", "2 / 2")
            preserved("reader restored")
            view.click("nav-apps", "provider-save-revoke")
            view.click("provider-save-revoke", "provider-save-allow")
            view.click("nav-board", "board-title", title)
            access.blocked(view, "save-as", "save-blocked")
            enabled(view, "board-read", True)
            view.node("board-selected", title)
            view.snapshot("saving-off")
            view.click("shell-connections", "provider-save-allow")
            access.confirm(view, "save")
            view.click("nav-board", "board-title", title)
            enabled(view, "save-as", True)
            view.node("board-position", "2 / 2")
            absent(view, "save-blocked", "picker-title")
            preserved("saving restored")
            view.snapshot("saving-on")

        # Even with identical titles, only the unchanged article can be read.
        # Leave the original XML and the profile untouched.
        with TemporaryDirectory(prefix="board-feed-") as directory:
            second.find("description").text = "Updated text under the same title."
            options.feed = Path(directory) / "partial.xml"
            feed.write(options.feed, encoding="utf-8", xml_declaration=True)
            view.report["inputs"]["partial.xml"] = sha256(options.feed)
            with view.session():
                view.click("nav-board", "board-title", "Article unavailable")
                view.node("board-position", "1 / 2")
                view.node("read-unavailable", "Reopen the original feed")
                enabled(view, "board-next-readable", True)
                view.snapshot("partial")
                view.click("board-next-readable", "board-title", title)
                view.node("board-position", "2 / 2")
                absent(view, "board-next-readable")
                view.click("board-read", "article-body", body)
                view.snapshot("read-again")
                view.click("nav-files", "file-list", path)
                require(view.node("file-list")[0]["name"] == path, "Unexpected file changes")
                preserved("partial feed")
        options.feed = original
        with view.session():
            view.click("nav-board", "board-title", other)
            view.node("board-position", "1 / 2")
            enabled(view, "board-read", True)
            absent(view, "read-unavailable", "board-next-readable")
            view.click("board-read", "article-body", other_body)
            view.snapshot("original-source")
            preserved("original feed restored")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    finally:
        options.feed = original
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_BOARD_RECOVERY_PASS", len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 760)
