#!/usr/bin/env python3
"""FTR-ECO-003: interrupt a real local save after publication on isolated X11.

Temporarily move only this disposable profile's task directory to prevent
terminal persistence. Never manufacture a task, receipt or Activity cursor.
"""
from contextlib import contextmanager, suppress
import hashlib
import json
import signal
from xml.etree import ElementTree

from foundation_task import hold_writer
from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require, sha256, until


class Interrupted(Exception):
    """Leave FoundationWindow.session without requesting a second exit."""


def stamp(path):
    stat = path.stat()
    return [stat.st_dev, stat.st_ino, stat.st_size, stat.st_mtime_ns, stat.st_ctime_ns, sha256(path)]


def drive(options, env, *, host, cli, storage, **_):
    process = None

    @contextmanager
    def tracked():
        nonlocal process
        with host() as process:
            yield process

    view = FoundationWindow(options, env, tracked, cli)
    root = storage.parents[1]
    tasks = root / "system" / "tasks"
    held = tasks.with_name("tasks-held")
    article = ElementTree.parse(options.feed).find("./channel/item")
    title = article.findtext("title")
    # Both repository RSS fixtures have a one-page article. Compute the
    # expectation from the selected input, independently of the Files receipt.
    link = article.findtext("link", "").strip()
    body = article.findtext("description").strip()
    if body.startswith("<p>"):
        body = "".join(ElementTree.fromstring(body).itertext()).strip()
    header = f"{title}\n{link}" if link else title
    content = f"{header}\n\n{body}\n".encode()
    digest = hashlib.sha256(content).hexdigest()
    relative = f"Documents/article-{digest[:16]}.txt"
    target = storage / relative
    checks = view.report["checks"] = {}

    def published():
        journals = list((root / "sandboxes").rglob("last-save.json"))
        if not journals:
            return None
        require(len(journals) == 1, "Ambiguous provider record")
        data = json.loads(journals[0].read_bytes())
        if not data["result"]:
            return None
        require(data["result"] == dict(status="saved", file=relative, bytes=len(content), sha256=digest)
                and data["binding"]["task"] == task and data["binding"]["access"],
                "No bound publication receipt for this task")
        return journals[0]

    def check(stage, recovered, first=False, connection=None):
        before = stamp(target)
        with view.session():
            if connection == "revoke":
                view.click("nav-apps", "provider-save-revoke")
                view.click("provider-save-revoke", "provider-save-allow")
            elif connection == "regrant":
                view.click("nav-apps", "provider-save-status", "Not allowed")
                view.click("provider-save-allow", "provider-save-confirm")
                view.click("provider-save-confirm", "provider-save-status", "Allowed")
            elif connection == "allowed":
                view.click("nav-apps", "provider-save-status", "Allowed")
            if connection is not None:
                expected_approval = "Not allowed" if connection == "revoke" else "Allowed"
                approval = view.node("provider-save-status", expected_approval)[0]["name"]
                require(approval == expected_approval, "Unexpected Save connection approval")
                view.snapshot("revocation" if connection == "revoke" else stage + "-approval")
            watch = "activity-watch-update" if first else "activity-watch-selected"
            line = view.click("nav-activity", watch)["name"]
            prefix = "Save updated" if first else "Selected"
            require(line == f"{prefix} · {label} · Check Files", "Wrong task or outcome")
            require(view.node("activity-count")[0]["name"] == "1 task", "Extra task")
            result = view.node("activity-result")[0]["name"]
            expected = f"Recovered after interruption · {len(content)} bytes" if recovered else "Check Files"
            require(result == expected, "Unexpected Activity result: " + result)
            view.node("activity-tip", "not confirmed" if recovered else "could not be verified")
            view.snapshot(stage + "-activity")
            node = view.click("activity-open-files", "file-receipt")
            receipt = json.loads(node["value"])
            require(("Original save unconfirmed" if recovered else "Save unconfirmed") in node["name"],
                    "Files must warn about unconfirmed authorship")
            require(receipt == (dict(status="recovered", file=relative, bytes=len(content), sha256=digest)
                                if recovered else dict(status="unknown")), "Unexpected Files receipt")
            view.snapshot(stage + "-files")
            pid = process.pid
        require(list(tasks.glob("*.json")) == [record], "Task set changed")
        row = json.loads(record.read_bytes())["snapshot"]
        require(row["id"] == task and row["status"] == {"Failed": "UnknownOutcome"},
                "Original task must remain unknown")
        require(stamp(target) == before and stamp(journal) == saved
                and list(target.parent.iterdir()) == [target], "Recovery changed the file or receipt")
        checks[stage] = dict(pid=pid, watch=line, activity=result, files=node["name"],
                             task="unknown", unchanged=before, providerUnchanged=True)
        if connection is not None:
            checks[stage]["approval"] = approval

    try:
        try:
            with suppress(Interrupted), view.session():
                view.click("nav-reader", "article-title", title)
                view.node("article-body", body)
                view.click("collect", "board-title", title)
                view.click("save-as", "picker-title", title)
                with hold_writer(storage, None, None):
                    item = view.click("save-documents", "file-task")
                    waiting = json.loads(item["value"])
                    require(waiting["phase"] == "waiting", "Worker escaped the library lock")
                    record, = tasks.glob("*.json")
                    accepted = json.loads(record.read_bytes())["snapshot"]
                    task = accepted["id"]
                    label = task[:8]
                    require(task == waiting["id"] and accepted["status"] == "Accepted"
                            and not target.exists(), "Expected a fresh accepted save")
                    original = stamp(record)
                    follow = "activity-follow-" + label
                    view.click("nav-activity", follow, "Follow")
                    view.click(follow, "activity-watch-selected", "Following · " + label)
                    view.snapshot("following")
                    view.click("activity-open-files", "file-task")
                    require(not held.exists(), "Unexpected fault directory")
                    tasks.rename(held)
                journal = until(published, "published Files receipt", timeout=25)
                require(target.read_bytes() == content, "Published bytes differ")
                saved = stamp(journal)
                process.kill()
                require(process.wait(timeout=10) == -signal.SIGKILL, "Writer did not stop as expected")
                view.report["fault"] = dict(pid=process.pid, signal="SIGKILL", published=True,
                                            terminalDirectoryUnavailable=True, syntheticSnapshot=False)
                raise Interrupted
        finally:
            if held.exists():
                require(not tasks.exists(), "Unexpected replacement task directory")
                held.rename(tasks)
        require(stamp(record) == original, "Accepted task was replaced before restart")
        check("verified", True, first=True)
        check("reopened", True)
        changed = bytes([content[0] ^ 1]) + content[1:]
        target.write_bytes(changed)
        check("same-size", False)
        target.write_bytes(content)
        check("restored", True)
        check("revoked", False, connection="revoke")
        check("revoked-reopen", False)
        check("regranted", False, connection="regrant")
        check("regranted-reopen", False, connection="allowed")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_SAVE_RECEIPT_PASS", len(checks), "reopens")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 1080)
