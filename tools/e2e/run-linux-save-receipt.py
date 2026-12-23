#!/usr/bin/env python3
"""FTR-ECO-003: recover after publication in three independent profiles.

Use X11 for unchanged and renewed approval. Set CAVETTO_FOUNDATION_TEST_BIN
to the same-revision cavetto-foundation-host library test executable for
the foreign-subject attempt at the Core boundary.
"""
from argparse import Namespace
from contextlib import contextmanager, suppress
import hashlib
import json
import os
from pathlib import Path
import signal
import stat
import subprocess
from xml.etree import ElementTree

from foundation_task import hold_writer
from foundation_x11 import FoundationWindow, foundation, run_linux_check
from project_sdk import require, sha256, until


RESTART_TEST = "save::tests::restart::process_exit_reopens_one_terminal_task_without_replaying_the_save"
UNKNOWN = {"Failed": "UnknownOutcome"}


class Interrupted(Exception):
    """Leave FoundationWindow.session without requesting an orderly exit."""


def read_json(path):
    return json.loads(path.read_bytes())


def only(paths, message):
    entries = list(paths)
    require(len(entries) == 1, message)
    return entries[0]


def stamp(path):
    metadata = path.lstat()
    require(stat.S_ISREG(metadata.st_mode), f"Expected a regular file: {path.name}")
    return {
        "device": metadata.st_dev, "inode": metadata.st_ino, "bytes": metadata.st_size,
        "mtimeNs": metadata.st_mtime_ns, "ctimeNs": metadata.st_ctime_ns, "sha256": sha256(path),
    }


def publication_stamp(target, journal):
    require(only(target.parent.iterdir(), "Unexpected export count") == target, "Wrong export")
    return {"file": stamp(target), "journal": stamp(journal), "exports": 1}


def checkpoint_stamp(path, task):
    require(read_json(path)["task"] == task, "Activity checkpoint belongs to a different task")
    return stamp(path)


def read_task(path, original, status):
    require(only(path.parent.glob("*.json"), "Unexpected task count") == path, "Wrong task journal")
    row = read_json(path)
    require(row["caller"] == original["caller"] and row["provider"] == original["provider"]
            and row["snapshot"]["id"] == original["snapshot"]["id"]
            and row["snapshot"]["status"] == status,
            "Task, its subjects or its outcome changed")
    return row


def write_report(out, name, report):
    (out / (name + ".json")).write_text(json.dumps(report, indent=2) + "\n")


def window_case(options, env, *, host, cli, storage, renew_approval, **_):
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
    policy = root / "system" / "presentation" / "provider-access.json"
    article = ElementTree.parse(options.feed).find("./channel/item")
    title = article.findtext("title")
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
        require(len(journals) == 1, "Ambiguous publication journal")
        data = read_json(journals[0])
        if not data["result"]:
            return None
        require(data["result"] == dict(status="saved", file=relative, bytes=len(content), sha256=digest)
                and data["binding"]["task"] == task and data["binding"]["access"],
                "No bound publication receipt for this task")
        return journals[0]

    def check(stage, *, first, expected_policy):
        with view.session():
            require(checkpoint_stamp(checkpoint, task) == (pending if first else consumed),
                    "Activity cursor changed before the observation")
            if renew_approval:
                view.click("nav-apps", "provider-save-status", "Allowed")
                require(view.node("provider-save-status")[0]["name"] == "Allowed",
                        "Renewed approval did not survive restart")
            require(read_json(policy) == expected_policy, "Unexpected approval at cold start")
            watch = "activity-watch-update" if first else "activity-watch-selected"
            line = view.click("nav-activity", watch)["name"]
            prefix = "Save updated" if first else "Selected"
            require(line == f"{prefix} · {label} · Check Files", "Wrong task or outcome")
            require(view.node("activity-count")[0]["name"] == "1 task", "Extra task")
            if not first:
                require(not cli("query", "--id", "activity-watch-update")["matches"],
                        "The terminal summary was delivered again")
            observed = checkpoint_stamp(checkpoint, task)
            require((observed["sha256"] != pending["sha256"]) if first else (observed == consumed),
                    "Expected exactly one terminal checkpoint advancement")
            result = view.node("activity-result")[0]["name"]
            expected = "Check Files" if renew_approval else f"Recovered after interruption · {len(content)} bytes"
            require(result == expected, "Unexpected Activity result: " + result)
            view.snapshot(stage + "-activity")
            node = view.click("activity-open-files", "file-receipt")
            receipt = json.loads(node["value"])
            expected_receipt = (dict(status="unknown") if renew_approval else
                                dict(status="recovered", file=relative, bytes=len(content), sha256=digest))
            require(receipt == expected_receipt, "Unexpected Files receipt")
            require(("Save unconfirmed" if renew_approval else "Original save unconfirmed") in node["name"],
                    "Files must warn about unconfirmed authorship")
            view.snapshot(stage + "-files")
            pid = process.pid
        require(checkpoint_stamp(checkpoint, task) == observed, "Leaving Activity changed its checkpoint")
        read_task(record, original, UNKNOWN)
        task_stamp = stamp(record)
        if not first or renew_approval:
            require(task_stamp == terminal, "Recovered task journal changed again")
        require(publication_stamp(target, journal) == frozen, "Recovery changed the export or publication journal")
        checks[stage] = dict(pid=pid, watch=line, receipt=receipt, taskJournal=task_stamp,
                             checkpointAdvanced=first, publicationUnchanged=True)
        return observed, task_stamp

    try:
        with suppress(Interrupted), view.session():
            view.click("nav-reader", "article-title", title)
            view.node("article-body", body)
            view.click("collect", "board-title", title)
            view.click("save-as", "picker-title", title)
            with hold_writer(storage, None, None):
                waiting = json.loads(view.click("save-documents", "file-task")["value"])
                require(waiting["phase"] == "waiting", "Worker escaped the library lock")
                record = only(tasks.glob("*.json"), "Expected one accepted task")
                original = read_json(record)
                task = original["snapshot"]["id"]
                label = task[:8]
                require(task == waiting["id"] and original["snapshot"]["status"] == "Accepted"
                        and not target.exists(), "Expected a fresh accepted save")
                accepted = stamp(record)
                original_policy = read_json(policy)
                endpoints = original_policy["save"]["Allowed"]
                for role, endpoint in zip(("caller", "provider"), endpoints, strict=True):
                    owner = original[role]
                    require((owner["app"], owner["installation"]) == (endpoint["role"], endpoint["installation"]),
                            "Save approval belongs to a different subject")
                require(original_policy["save_approval"], "Missing original approval generation")
                follow = "activity-follow-" + label
                view.click("nav-activity", follow, "Follow")
                view.click(follow, "activity-watch-selected", "Following · " + label)
                checkpoint = only((root / "sandboxes").rglob("activity-save.json"),
                                  "Expected one pending Activity checkpoint")
                pending = checkpoint_stamp(checkpoint, task)
                view.snapshot("following")
                view.click("activity-open-files", "file-task")
                require(not held.exists(), "Unexpected fault directory")
                tasks.rename(held)
            journal = until(published, "published Files receipt", timeout=25)
            require(journal.with_name("activity-save.json") == checkpoint, "Publication has a different owner")
            frozen = publication_stamp(target, journal)
            require(frozen["file"]["sha256"] == digest, "Published bytes differ")
            # Wait for Core's terminal persistence attempt while the task
            # directory is unavailable, then put it back before killing
            # the writer. Files is open, so Activity cannot consume yet.
            unknown = view.node("file-receipt", "Save unconfirmed")[0]
            require(json.loads(unknown["value"]) == {"status": "unknown"},
                    "The interrupted task did not reach the expected persistence failure")
            require(not tasks.exists(), "Unexpected replacement task directory")
            held.rename(tasks)
            process.kill()
            require(process.wait(timeout=10) == -signal.SIGKILL, "Writer did not stop as expected")
            view.report["fault"] = dict(pid=process.pid, signal="SIGKILL", published=True,
                                        terminalDirectoryUnavailable=True)
            raise Interrupted

        require(stamp(record) == accepted, "Accepted task was replaced before restart")
        require(checkpoint_stamp(checkpoint, task) == pending, "Writer consumed the checkpoint")
        require(publication_stamp(target, journal) == frozen, "Publication changed after process loss")
        view.report.update(task=task, publication=frozen, pendingCheckpoint=pending)

        expected_policy = original_policy
        if renew_approval:
            # The first recovery after the new approval still uses the original
            # unconsumed checkpoint. Apps does not open or follow Activity.
            with view.session():
                require(checkpoint_stamp(checkpoint, task) == pending, "Cursor already consumed before revocation")
                view.click("nav-apps", "provider-save-revoke")
                view.click("provider-save-revoke", "provider-save-status", "Not allowed")
                revoked = read_json(policy)
                require(revoked["save"] == "Revoked" and revoked["save_approval"] == original_policy["save_approval"],
                        "Original Save approval was not revoked")
                require(checkpoint_stamp(checkpoint, task) == pending, "Revocation consumed the cursor")
                view.click("provider-save-allow", "provider-save-confirm")
                view.click("provider-save-confirm", "provider-save-status", "Allowed")
                expected_policy = read_json(policy)
                require(expected_policy["save"] == original_policy["save"]
                        and expected_policy["save_approval"]
                        and expected_policy["save_approval"] != original_policy["save_approval"],
                        "Regrant did not create a new approval for the original subjects")
                view.snapshot("renewed-approval")
            require(checkpoint_stamp(checkpoint, task) == pending, "Regrant consumed the original cursor")
            require(publication_stamp(target, journal) == frozen, "Regrant changed the publication")
            read_task(record, original, UNKNOWN)
            terminal = stamp(record)
            view.report["approval"] = dict(sameSubjects=True, generationChanged=True, pendingPreserved=True)

        consumed, terminal = check("first-recovery", first=True, expected_policy=expected_policy)
        check("reopened", first=False, expected_policy=expected_policy)
    except Exception:
        write_report(options.out, "failure", view.report)
        raise
    write_report(options.out, "report", view.report)
    return task


def foreign_case(binary, root, out, env):
    # The bundled X11 Activity view always resumes as Files. Reuse the
    # existing fixture that passes the real untouched Files cursor as Board.
    def stage(name, code):
        stage_env = dict(env, CAVETTO_TEST_FILES_RESTART=str(root), CAVETTO_TEST_FILES_STAGE=name)
        result = subprocess.run([binary, "--exact", RESTART_TEST], env=stage_env,
                                capture_output=True, text=True, timeout=60)
        (out / (name + ".log")).write_text(result.stdout + result.stderr)
        require(result.returncode == code and "running 1 test" in result.stdout,
                f"Unexpected fixture outcome at {name}")

    stage("bound-check", 71)
    state = Path(read_json(root / "files-state.json"))
    require(state.resolve().is_relative_to(root / "sandboxes"), "Fixture escaped its sandbox")
    journal = state / "last-save.json"
    data = read_json(journal)
    task = data["binding"]["task"]
    require(data["binding"]["access"] and data["result"]["status"] == "saved",
            "Foreign case lacks a bound publication")
    target = root / "home" / data["file"]
    require(target.parent == root / "home" / "Archive", "Unexpected fixture export path")
    checkpoint = state / "activity-save.json"
    pending = checkpoint_stamp(checkpoint, task)
    frozen = publication_stamp(target, journal)
    require(frozen["file"]["sha256"] == data["result"]["sha256"], "Foreign case export differs from its receipt")
    record = root / "system" / "tasks" / (task + ".json")
    original = read_task(record, read_json(record), "Accepted")
    require(original["caller"]["app"] != original["provider"]["app"], "Foreign subject matches Files")

    stage("verify-bound-foreign", 0)
    read_task(record, original, UNKNOWN)
    require(checkpoint_stamp(checkpoint, task) == pending, "Foreign attempt consumed the checkpoint")
    require(publication_stamp(target, journal) == frozen, "Foreign attempt changed the publication")
    write_report(out, "report", dict(task=task, fixtureSha256=sha256(binary), negative="RESYNC_REQUIRED",
                                     pendingPreserved=True, publication=frozen, taskJournal=stamp(record)))
    return task


def drive(options, env, *, storage, **_):
    suite = storage.parents[1]
    executable = os.environ.get("CAVETTO_FOUNDATION_TEST_BIN")
    require(executable, "Set CAVETTO_FOUNDATION_TEST_BIN to the matching library test executable")
    binary = Path(executable).resolve()
    require(binary.is_file() and os.access(binary, os.X_OK), "Library test executable is not runnable")
    tasks = []
    for name in ("same-approval", "renewed-approval"):
        root = suite / name
        root.mkdir()
        case = Namespace(**vars(options))
        case.out = options.out / name
        tasks.append(foundation.verify(
            case, env, root,
            driver=lambda **kw: window_case(case, env, renew_approval=name == "renewed-approval", **kw),
        ))
    foreign_root = suite / "foreign-subject"
    foreign_root.mkdir()
    foreign_out = options.out / "foreign-subject"
    foreign_out.mkdir()
    tasks.append(foreign_case(binary, foreign_root, foreign_out, env))
    require(len(set(tasks)) == 3, "The three profiles did not publish independent tasks")
    print("LINUX_SAVE_RECEIPT_PASS", len(tasks), "independent profiles")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 1080)
