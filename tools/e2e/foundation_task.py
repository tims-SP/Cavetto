"""Exercise an actual competing writer without slowing down product code."""
from contextlib import contextmanager
import json
import os


@contextmanager
def hold_writer(storage, page, library):
    if page:
        # The lock remains held until the test has verified the task state.
        page.evaluate("""async name => {
          if (!navigator.locks) throw Error("This case requires Web Locks");
          await new Promise((resolve, reject) => {
            window.writerDone = navigator.locks.request("cavetto-save/" + name, () =>
              new Promise(release => {
                window.releaseWriter = release;
                resolve();
              }));
            window.writerDone.catch(reject);
          });
        }""", library)
        try:
            yield
        finally:
            page.evaluate("""async () => {
              window.releaseWriter();
              await window.writerDone;
              delete window.releaseWriter;
              delete window.writerDone;
            }""")
    else:
        with (storage / ".save.lock").open("a+b") as guard:
            if os.name == "nt":
                import msvcrt
                guard.seek(0)
                msvcrt.locking(guard.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
            yield


def cancel_and_retry(storage, page, library, click, query, until, capture, receipt, no_files, *, device=None):
    def competing_writer():
        if device and device.android:
            return device.hold_writer()
        # The Simulator's data container lives on the Mac and shares flock.
        return hold_writer(device.root if device else storage, page, library)

    samples = {}

    def task(phase):
        def current():
            hit = query("file-task")
            if hit and hit.get("value"):
                info = json.loads(hit["value"])
                if info["phase"] == phase:
                    return info
        return until(current, 15)

    with competing_writer():
        click("save-documents")
        first = samples["waiting"] = task("waiting")
        assert first["totalBytes"] > 0 and first["preparedBytes"] == 0
        assert not receipt() and no_files()
        capture("task-waiting")
        click("skin-switch")
        click("nav-reader")
        assert not query("file-task") and not query("save-stop")
        click("nav-board")
        click("save-as")
        assert not query("picker-title")
        click("skin-switch")
        samples["reattached"] = task("waiting")
        assert samples["reattached"] == first
        click("save-stop")
        assert until(receipt) == {"status":"cancelled"}
        end = samples["cancelled"] = task("finished")
        assert end["id"] == first["id"] and end["revision"] > first["revision"]
        assert end["preparedBytes"] == 0 and not query("save-stop") and no_files()
        assert query("file-task")["name"] == "No file was created."
        capture("task-cancelled")
    assert no_files()
    click("nav-board")
    click("save-as")
    with competing_writer():
        click("save-documents")
        retry = samples["retry"] = task("waiting")
        assert retry["id"] != first["id"] and not receipt()
        assert retry["totalBytes"] == first["totalBytes"] and no_files()
    saved = until(receipt)
    end = samples["finished"] = task("finished")
    assert end["id"] == retry["id"] and end["revision"] > retry["revision"]
    assert saved["status"] == "saved" and saved["bytes"] == end["preparedBytes"] == end["totalBytes"]
    assert not query("save-stop")
    return samples


def interrupt_native_publication(storage, saved, click, node, receipt, until):
    """Keep a genuine provider publication and interrupt only the task commit."""
    root = storage.parents[1]
    tasks = root / "system" / "tasks"
    held = tasks.with_name("tasks-held")
    target = storage / saved["file"]
    # Both files belong to this disposable signed-install fixture. Retain
    # the first export independently while the new writer uses the same path.
    previous = root / "original-export"
    assert not previous.exists() and not held.exists()
    target.rename(previous)
    click("nav-board")
    click("save-as")
    moved = False
    try:
        with hold_writer(storage, None, None):
            click("save-documents")
            waiting = json.loads(node("file-task")["value"])
            assert waiting["phase"] == "waiting" and not target.exists()
            task = waiting["id"]
            journal, = (p for p in tasks.glob("*.json")
                        if json.loads(p.read_bytes())["snapshot"]["id"] == task)
            accepted = journal.read_bytes()
            assert json.loads(accepted)["snapshot"]["status"] == "Accepted"
            click("nav-activity")
            click("activity-follow-" + task[:8])
            assert node("activity-watch-selected")["name"] == "Following · " + task[:8] + " · Waiting for the library"
            click("activity-open-files")
            assert json.loads(node("file-task")["value"])["id"] == task
            tasks.rename(held)
            moved = True
        assert until(receipt) == {"status": "unknown"}
    finally:
        if moved:
            assert not tasks.exists()
            held.rename(tasks)
    assert journal.read_bytes() == accepted and target.read_bytes() == previous.read_bytes()
    proof, = (root / "sandboxes").rglob("last-save.json")
    record = json.loads(proof.read_bytes())
    assert record["result"] == saved and record["binding"]["task"] == task and record["binding"]["access"]
    return task, journal, accepted, proof, proof.read_bytes()


def verify_native_recovery(interruption, saved, click, node, receipt, until):
    task, journal, accepted, proof, published = interruption
    label = task[:8]
    # Matching bytes alone cannot turn a failed job into a success. Activity
    # must recheck this exact task under the still-live Files authorization.
    assert until(receipt) == {"status": "unknown"}
    click("nav-activity")
    assert node("activity-watch-update")["name"] == "Save updated · " + label + " · Check Files"
    assert node("activity-result")["name"] == f"Recovered after interruption · {saved['bytes']} bytes"
    click("activity-open-files")
    assert "Original save unconfirmed" in node("file-receipt")["name"]
    # App reload replaces the VM. The live Core still owns the task and
    # must leave both original records intact until the next process start.
    assert journal.read_bytes() == accepted and proof.read_bytes() == published


def snapshot_conflict(interruption, conflict):
    """The explicit retry superseded the interrupted save before the process exited."""
    _, _, _, proof, _ = interruption
    current = proof.read_bytes()
    assert conflict["status"] == "conflict" and json.loads(current)["result"] == conflict
    return current


def verify_restarted_task(interruption, before_restart):
    task, journal, accepted, proof, _ = interruption
    result = json.loads(journal.read_bytes())["snapshot"]
    assert result["id"] == task and result["status"] == {"Failed": "UnknownOutcome"}
    assert result["revision"] > json.loads(accepted)["snapshot"]["revision"]
    assert proof.read_bytes() == before_restart, "Save publication changed across restart"
    return {"task": task[:8], "outcome": "unknown", "publication_unchanged": True}
