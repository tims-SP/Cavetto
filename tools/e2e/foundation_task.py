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
