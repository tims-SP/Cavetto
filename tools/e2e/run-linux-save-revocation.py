#!/usr/bin/env python3
"""FTR-ECO-003. Revoke Board to Files while a second article waits for the writer.

Use the bundled welcome feed and a fresh --out directory. The private X11
desktop, profile and Host sessions come from the ordinary Foundation runner.
"""
from hashlib import sha256
from importlib import import_module
import json
from xml.etree import ElementTree

from foundation_task import hold_writer
from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require

access = import_module("run-linux-connections")
board = import_module("run-linux-board-recovery")
stamp = import_module("run-linux-save-receipt").stamp


class Article:
    def __init__(self, item, folder):
        self.title = item.findtext("title")
        body = item.findtext("description")
        require(self.title and body and not item.findtext("link"), "Use the plain-text welcome feed")
        self.content = f"{self.title}\n\n{body}\n".encode()
        digest = sha256(self.content).hexdigest()
        self.name = f"article-{digest[:16]}.txt"
        self.receipt = dict(status="saved", file=f"{folder}/{self.name}", bytes=len(self.content), sha256=digest)


class SaveHistory:
    """Compare Scene tasks with the independent task journal and actual publications."""

    def __init__(self, storage):
        self.home = storage
        self.root = storage.parents[1]
        self.files = {}
        self.tasks = {}
        self.waiting = None
        self.publication = None

    def observe(self, task, article, outcome):
        key, revision = task["id"], task["revision"]
        total = len(article.content)
        prepared = total if outcome == "saved" else 0
        phase = "waiting" if outcome == "waiting" else "finished"
        require(task["phase"] == phase and task["totalBytes"] == total and task["preparedBytes"] == prepared
                and type(revision) is int and revision > 0,
                f"Wrong {outcome} progress")
        if outcome == "cancelled":
            require(self.waiting and key == self.waiting["id"] and revision > self.waiting["revision"],
                    "Cancellation did not finish the waiting task")
            self.waiting = None
            status = "Cancelled"
        else:
            require(key not in self.tasks and not self.waiting, "Reused or overlapping save")
            if outcome == "waiting":
                self.waiting = task
                status = "Accepted"
            else:
                require(outcome == "saved", "Unknown save outcome")
                receipt = article.receipt
                status = {"Succeeded": dict(name=article.name, bytes=total, sha256=receipt["sha256"])}
                target = self.home / receipt["file"]
                require(target.read_bytes() == article.content, "Export differs from RSS content")
                self.files[target] = stamp(target)
                journal, = (self.root / "sandboxes").rglob("last-save.json")
                record = json.loads(journal.read_bytes())
                require(record["result"] == receipt and record["binding"]["task"] == key,
                        "Files publication belongs to a different article or task")
                self.publication = (journal, stamp(journal))
        self.tasks[key] = dict(id=key, status=status, completed=prepared, total=total, revision=revision)
        self.unchanged()
        return dict(outcome=outcome, revision=revision, preparedBytes=prepared, totalBytes=total)

    def unchanged(self):
        files = {path: stamp(path) for path in self.home.rglob("*")
                 if path.is_file() and path != self.home / ".save.lock"}
        require(files == self.files, "Cavetto Home changed")
        journal, = (self.root / "sandboxes").rglob("last-save.json")
        require((journal, stamp(journal)) == self.publication, "Last confirmed receipt changed")
        paths = list((self.root / "system/tasks").glob("*.json"))
        require({p.stem for p in paths} == self.tasks.keys(), "Missing or replayed task")
        for path in paths:
            row = json.loads(path.read_bytes())
            require(row["caller"]["app"] == "staging-board" and row["provider"]["app"] == "file-manager",
                    "Unexpected task participants")
            actual, expected = row["snapshot"], self.tasks[path.stem]
            if expected["status"] == "Accepted":
                # Running progress is live. The journal keeps the initial acceptance until completion.
                require(0 < actual["revision"] <= expected["revision"], "Invalid acceptance revision")
                expected = dict(expected, revision=actual["revision"])
            require(actual == expected, "Task progress or outcome disagrees with Files")


def drive(options, env, *, host, cli, storage, **_):
    view = FoundationWindow(options, env, host, cli)
    first, second = ElementTree.parse(options.feed).findall("./channel/item")
    a, b = Article(first, "Documents"), Article(second, "Archive")
    require(a.name != b.name, "Use distinct articles")
    library = SaveHistory(storage)
    stages = view.report["saves"] = {}

    def observe(step, article, outcome, text):
        task = json.loads(view.node("file-task", text)[0]["value"])
        stages[step] = library.observe(task, article, outcome)

    def receipt(step, expected):
        item = view.node("file-receipt")[0]
        require(item.get("bounds") and json.loads(item["value"]) == expected, "Wrong Files receipt")
        board.absent(view, "picker-title", "save-stop")
        if expected["status"] == "saved":
            view.click("file-receipt-toggle", "file-digest")
            digest = view.node("file-digest")[0]["name"].replace(" ", "")
            require(digest == expected["sha256"], "Wrong digest in Show receipt")
        else:
            board.absent(view, "file-digest", "file-receipt-toggle")
        view.report.setdefault("receipts", {})[step] = expected
        view.snapshot(step)

    def denied(step, expected):
        view.click("nav-board", "board-title", b.title)
        access.blocked(view, "save-as", "save-blocked")
        board.enabled(view, "board-read", True)
        x, y, w, h = view.bounds(view.node("save-as")[0])
        point = [x + w // 2, y + h // 2]
        require(w > 0 and h > 0 and 0 < point[0] < view.client[0] and 0 < point[1] < view.client[1],
                "Save as outside window")
        # Disabled controls need not advance Scene. Synchronize on navigation
        # before checking that the press did not submit another task.
        view.window.click(*point)
        view.report.setdefault("disabledClicks", {})[step] = point
        board.absent(view, "picker-title")
        view.snapshot(step)
        item = view.click("nav-files", "file-receipt")
        require(json.loads(item["value"]) == expected, "Disabled Save as changed the receipt")
        library.unchanged()

    try:
        with view.session():
            view.click("nav-reader", "article-title", a.title)
            view.click("collect", "board-title", a.title)
            view.click("save-as", "picker-title", a.title)
            view.click("save-documents", "file-receipt", "Verified")
            observe("first", a, "saved", "Export complete")
            receipt("first", a.receipt)

            view.click("nav-reader", "article-title", a.title)
            view.click("article-next", "article-title", b.title)
            view.click("collect", "board-title", b.title)
            view.click("save-as", "picker-title", b.title)
            with hold_writer(storage, None, None):
                view.click("save-archive", "save-stop")
                observe("waiting", b, "waiting", "Waiting for the library")
                board.absent(view, "file-receipt")
                view.snapshot("waiting")
                view.click("nav-apps", "provider-save-revoke")
                library.unchanged()
                view.click("provider-save-revoke", "provider-save-allow")
                access.connections(view, "revoked", collect=True, save=False)
                # Never click Cancel save or release the writer before observing cancellation.
                view.click("nav-files", "file-receipt", "Save cancelled")
                observe("cancelled", b, "cancelled", "No file was created.")
                receipt("cancelled", {"status": "cancelled"})
            denied("blocked", {"status": "cancelled"})
        library.unchanged()

        with view.session():
            view.click("nav-apps", "provider-save-allow")
            access.connections(view, "still-revoked", collect=True, save=False)
            denied("blocked-reopened", a.receipt)
            receipt("first-reopened", a.receipt)
            view.click("nav-apps", "provider-save-allow")
            access.confirm(view, "save")
            access.connections(view, "restored", collect=True, save=True)
            view.click("nav-board", "board-title", b.title)
            board.enabled(view, "save-as", True)
            board.absent(view, "picker-title")
            view.click("save-as", "picker-title", b.title)
            board.absent(view, "file-receipt")
            library.unchanged()
            view.click("save-archive", "file-receipt", "Verified")
            observe("retry", b, "saved", "Export complete")
            receipt("retry", b.receipt)

        with view.session():
            view.click("nav-files", "file-receipt", "Verified")
            receipt("retry-reopened", b.receipt)
        library.unchanged()
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_SAVE_REVOCATION_PASS", len(view.report["clicks"]), "controls")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 1080)
