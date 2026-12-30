#!/usr/bin/env python3
"""Retry a failed export, find its source in Reader and reopen its saved copy in Books.

Spec: FTR-ECO-003. Use the welcome feed and the disposable profile created by
run_linux_check. All data, including the failure fixtures, stays in this profile.
"""
import hashlib
import json
from xml.etree import ElementTree

from foundation_task import hold_writer
from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def drive(options, env, *, host, cli, storage, read_file, no_files, **_):
    view = FoundationWindow(options, env, host, cli)
    first, second = ElementTree.parse(options.feed).findall("./channel/item")
    title, other = first.findtext("title"), second.findtext("title")
    body = first.findtext("description")
    expected = f"{title}\n\n{body}\n".encode()
    digest = hashlib.sha256(expected).hexdigest()
    destination = f"Documents/article-{digest[:16]}.txt"

    def receipt(step, status):
        data = json.loads(view.node("file-receipt")[0]["value"])
        require(data["status"] == status, f"Unexpected receipt at {step}")
        view.report.setdefault("receipts", {})[step] = data
        return data

    def task(step, phase):
        data = json.loads(view.node("file-task")[0]["value"])
        require(data["phase"] == phase and data["totalBytes"] == len(expected), f"Wrong task at {step}")
        view.report.setdefault("tasks", {})[step] = data
        return data

    def absent(*names):
        for name in names:
            require(not cli("query", "--id", name)["matches"], f"Unexpected {name}")

    try:
        with view.session():
            view.click("nav-reader", "article-title", title)
            view.click("collect", "board-title", title)
            view.click("save-as", "picker-title", title)

            # A regular file occupies the folder name. Never replace that file.
            archive = storage / "Archive"
            marker = b"unrelated local file"
            with archive.open("xb") as handle:
                handle.write(marker)
            view.click("save-archive", "file-recovery", "different folder")
            require(receipt("destination", "failed")["reason"] == "Destination unavailable",
                    "Expected destination failure before admission")
            absent("file-task", "file-digest", "save-stop")
            require(no_files() and archive.read_bytes() == marker, "Changed the occupied destination")
            view.snapshot("destination")
            archive.rename(storage / "fixture-archive")

            # A different article becomes current. Returning to the last request
            # only selects the original reference. It cannot authorize a write.
            view.click("nav-reader", "article-title", title)
            view.click("article-next", "article-title", other)
            view.click("collect", "board-title", other)
            view.click("board-last-request", "board-title", title)
            view.node("board-position", "2 / 2")
            absent("picker-title", "board-last-request")
            require(no_files(), "Navigating to the reference wrote a file")
            view.snapshot("reference")
            view.click("save-as", "picker-title", title)
            absent("file-recovery", "file-receipt")

            # Block acquisition of the writer with an ordinary directory in
            # this new Home. The task must fail without publishing any bytes.
            lock = storage / ".save.lock"
            lock.mkdir()
            view.click("save-documents", "file-recovery", "storage space")
            require(receipt("writer", "failed")["reason"] == "I/O failure", "Expected writer failure")
            view.node("file-task", "Export failed")
            failed = task("writer", "finished")
            absent("file-digest", "save-stop")
            require(no_files() and failed["preparedBytes"] == 0, "Failed writer published data")
            view.snapshot("writer")
            lock.rename(storage / "fixture-writer")

            view.click("nav-board", "board-title", title)
            view.click("save-as", "picker-title", title)
            with hold_writer(storage, None, None):
                view.click("save-documents", "save-stop")
                waiting = task("waiting", "waiting")
                require(waiting["id"] != failed["id"], "Retry reused the failed task")
                view.click("save-stop", "file-recovery", "try again")
                receipt("cancelled", "cancelled")
                cancelled = task("cancelled", "finished")
                require(cancelled["id"] == waiting["id"] and cancelled["revision"] > waiting["revision"]
                        and no_files(), "Cancelled retry was not settled")
                view.snapshot("cancelled")

            view.click("nav-board", "board-title", title)
            view.click("save-as", "picker-title", title)
            view.click("save-documents", "file-receipt", "Verified")
            saved = receipt("retry", "saved")
            end = task("retry", "finished")
            require(end["id"] not in {waiting["id"], failed["id"]} and end["preparedBytes"] == len(expected),
                    "Final save did not complete independently")
            require(saved["file"] == destination and saved["sha256"] == digest
                    and saved["bytes"] == len(expected) and read_file(storage / destination) == expected,
                    "Export and selected article differ")
            require(view.node("file-list")[0]["name"] == destination, "Unexpected exports")
            require((storage / "fixture-archive").read_bytes() == marker, "Unrelated file changed")
            absent("file-recovery", "save-stop")
            view.snapshot("retry")
            view.click("file-receipt-toggle", "file-receipt-locate")
            require(view.node("file-digest")[0]["name"].replace(" ", "") == digest, "Wrong checksum shown")
            view.click("file-receipt-locate", "file-matches", "Matches · 1")
            require(view.node("file-list")[0]["name"] == destination, "Located a different file")
            view.snapshot("located")

            # Reader follows the original reference, even though it last displayed
            # a different item. Filtering alone must not open a story.
            view.click("nav-board", "board-title", title)
            field = view.click("board-titles", "board-search")
            x, y, width, height = view.bounds(field)
            view.window.click(x + width // 2, y + height // 2)
            view.window.type("story")
            view.node("board-list-count", "Matches · 1")
            view.node("board-selected", title)
            view.click("board-read", "article-body", body)
            view.node("article-title", title)
            view.snapshot("original")

            # Books imports the actual exported text. Check both passages and
            # persist a bookmark on the second one before closing the process.
            view.click("nav-books", "book-exports")
            view.click("book-exports", "book-source-pick-0", destination)
            view.click("book-source-pick-0", "book-import")
            view.node("book-candidate", destination)
            heading = view.click("book-import", "book-passage", title)["name"]
            passage = view.click("book-page-next", "book-passage", body)["name"]
            require(f"{heading}\n\n{passage}\n".encode() == expected, "Books opened a different export")
            view.click("book-bookmark", "book-bookmark", "Remove bookmark")
            view.snapshot("imported")

        with view.session():
            restored = view.click("nav-books", "book-passage", body)
            require(restored["name"] == body, "Restored the wrong passage")
            view.node("book-title", destination)
            view.node("book-bookmark", "Remove bookmark")
            view.snapshot("reopened")
            listing = view.click("nav-files", "file-list", destination)
            require(listing["name"] == destination and read_file(storage / destination) == expected,
                    "Restart changed or duplicated the export")
            reopened = json.loads(view.node("file-receipt")[0]["value"])
            require(reopened["status"] in ("saved", "recovered") and reopened["file"] == destination
                    and reopened["sha256"] == digest and reopened["bytes"] == len(expected),
                    "Receipt changed on restart")
            view.report["receipts"]["reopened"] = reopened
            view.snapshot("preserved")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_FILES_RETRY_PASS", len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 760)
