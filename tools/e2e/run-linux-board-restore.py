#!/usr/bin/env python3
"""Keep the selected reference when a concurrent Board restore rejects collection.

Spec: FTR-ECO-003. Restore only an earlier Board index produced by the real app
inside run_linux_check's disposable profile. Use no file picker or external feed.
"""
import hashlib
from importlib import import_module
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.etree import ElementTree

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require, sha256

read_reference_ids = import_module("run-linux-board-references").read_reference_ids


def drive(options, env, *, host, cli, storage, no_files, **_):
    title = "Field notes"
    first, second = "The northern route.", "The southern route."
    entries = [(title, first), (title, second), ("Recent entry", "Mountain pass."), ("New entry", "Harbour.")]
    key = hashlib.sha256(b"staging-board").hexdigest()
    index = storage.parents[1] / "sandboxes" / key / "business" / "board.json"

    def article_id(text):
        return hashlib.sha256(f"{title}\n\n{text}\n".encode()).hexdigest()

    with TemporaryDirectory(prefix="board-restore-") as directory:
        options.feed = Path(directory) / "original.xml"
        channel = ElementTree.Element("channel")
        for heading, body in entries:
            item = ElementTree.SubElement(channel, "item")
            ElementTree.SubElement(item, "title").text = heading
            ElementTree.SubElement(item, "description").text = body
        rss = ElementTree.Element("rss")
        rss.append(channel)
        ElementTree.ElementTree(rss).write(options.feed)
        view = FoundationWindow(options, env, host, cli)

        def unchanged(step):
            require(index.read_bytes() == backup and index.stat().st_mtime_ns == restored_time,
                    f"Board wrote to the restored collection at {step}")
            require(no_files(), "Unexpected file export")
            view.report.setdefault("unchanged", []).append(step)

        try:
            with view.session():
                view.click("nav-reader", "article-body", first)
                view.click("collect", "board-title", title)
                view.click("nav-reader", "article-body", first)
                view.click("article-next", "article-body", second)
                view.click("collect", "board-position", "1 / 2")
                backup = index.read_bytes()
                read_reference_ids(backup, [article_id(second), article_id(first)], "before restore")
                view.report["backup"] = sha256(index)
                view.click("nav-reader", "article-body", second)
                view.click("article-next", "article-title", "Recent entry")
                view.click("collect", "board-position", "1 / 3")
                view.click("board-prev", "board-position", "3 / 3")
                view.click("board-read", "article-body", first)
                view.click("article-prev", "article-title", "New entry")

                # Restoring an earlier, valid copy changes the first item.
                # The Host must refuse the pending collect against stale state.
                index.write_bytes(backup)
                restored_time = index.stat().st_mtime_ns
                view.click("collect", "shell-status", "Cannot update the board")
                unchanged("rejected")
                view.click("nav-board", "board-retry")
                view.snapshot("unavailable")
                view.click("board-retry", "board-title", title)
                actual = view.node("board-position")[0]["name"]
                view.report["restoredPosition"] = actual
                view.snapshot("restored")
                require(actual == "2 / 2", f"Retry changed the selected reference to {actual}")
                view.click("board-read", "article-body", first)
                unchanged("read")
                view.snapshot("selected")

            channel.findall("item")[1].find("description").text = "An updated southern route."
            options.feed = Path(directory) / "updated.xml"
            ElementTree.ElementTree(rss).write(options.feed)
            view.report["inputs"]["updated.xml"] = sha256(options.feed)
            with view.session():
                view.click("nav-board", "board-title", "Article unavailable")
                require(not view.node("board-read")[0]["states"]["enabled"], "Opened a changed reference")
                view.click("board-next-readable", "board-position", "2 / 2")
                view.click("board-read", "article-body", first)
                unchanged("restart")
                view.snapshot("reopened")
        except Exception:
            (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
            raise
        (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
        print("LINUX_BOARD_RESTORE_PASS", len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 760)
