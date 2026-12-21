"""Exercise signed app lifecycle through the production dialog and real Rune inputs."""
import argparse
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import tempfile
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

product = importlib.import_module("run-web-product")
NOTE = "Private lifecycle note"
APP = "org.example.notes"

# Read-only inspection of this fresh QA origin, independent of the catalog UI.
OBSERVE = """async ({backend, installation}) => {
  const prefix = "system/packages/org.example.notes/";
  const path = key => "sandboxes/org.example.notes/business/" + installation + "/" + key + ".json";
  let read, db;
  if (backend === "opfs") {
    const root = await (await navigator.storage.getDirectory()).getDirectoryHandle("cavetto-foundation");
    read = async (key, json = false) => {
      const parts = key.split("/");
      let dir = root;
      try {
        for (const part of parts.slice(0, -1)) dir = await dir.getDirectoryHandle(part);
        const file = await (await dir.getFileHandle(parts.at(-1))).getFile();
        return json ? JSON.parse(await file.text()) : file.size;
      } catch (error) {
        if (error.name !== "NotFoundError") throw error;
      }
    };
  } else {
    const get = req => new Promise((resolve, reject) => {
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    db = await get(indexedDB.open("cavetto-foundation"));
    read = key => get(db.transaction("state").objectStore("state").get(key));
  }
  try {
    const {active, highest, publisher, digest, state, enabled, installation:id, retained, cleanup} =
      await read(prefix + "selection.json", true);
    const slots = await Promise.all(["a", "b"].map(async k => Boolean(await read(prefix + k))));
    const data = installation && await Promise.all(["a", "b"].map(async k => Boolean(await read(path(k)))));
    return {active, highest, publisher, digest, state, enabled, id, slots, data,
      retained:!!retained, cleanup:!!cleanup};
  } finally { db?.close(); }
}"""

# One-shot I/O failure in the isolated browser only. Do not alter requested
# signatures, authorization decisions, verifier responses or package records.
FAULT = """({backend, cleanup}) => {
  const proto = backend === "opfs"
    ? cleanup ? FileSystemDirectoryHandle.prototype : FileSystemFileHandle.prototype
    : IDBObjectStore.prototype;
  const method = backend === "opfs" ? cleanup ? "removeEntry" : "createWritable" : cleanup ? "delete" : "put";
  const original = proto[method];
  const filename = cleanup ? "a" : "selection.json";
  proto[method] = function(...args) {
    const target = backend === "opfs" ? cleanup ? args[0] : this.name : args[cleanup ? 0 : 1];
    if (target !== (backend === "opfs" ? filename : "system/packages/org.example.notes/" + filename)) {
      return original.apply(this, args);
    }
    proto[method] = original;
    if (backend === "opfs") return Promise.reject(new DOMException("QA write failure", "QuotaExceededError"));
    const request = original.apply(this, args);
    this.transaction.abort();
    return request;
  };
}"""


def exercise(page, origin, args, report, phase):
    backend = args.backend
    if backend == "idb":
        page.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
    page.set_default_timeout(15000)
    page.on("pageerror", lambda error: report["errors"].append(str(error)))
    page.on("worker", lambda worker: report["workers"].append(urlsplit(worker.url).path))
    response = page.goto(origin, wait_until="domcontentloaded")
    assert response.ok and response.from_service_worker == (phase != "install")
    page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=60000)
    assert page.is_hidden("#startup")
    page.wait_for_function("() => !!navigator.serviceWorker.controller")
    shell = set(page.workers)
    assert len(shell) == 8
    snapshot = "async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot"
    main = page.evaluate_handle(snapshot)
    app = page.locator("#installed-app")
    manager = page.locator("#package-review")
    status = manager.locator("[role=status]")
    close = manager.locator("#package-close")

    def node(key, text="", frame=None):
        target, getter = frame or (page, main)
        handle = target.wait_for_function(product.LOOKUP, arg=dict(snapshot=getter, id=key, text=text, after=0))
        try:
            return handle.json_value()
        finally:
            handle.dispose()

    def click(key, frame=None):
        b = node(key, frame=frame)["bounds"]
        point = [b["x"] + b["width"]/2, b["y"] + b["height"]/2]
        target = frame[0] if frame else page
        target.evaluate("() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))")
        assert target.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", point)
        if frame:
            box = app.locator("iframe").bounding_box()
            point = [point[0]+box["x"], point[1]+box["y"]]
        page.mouse.click(*point)

    def record(label, installation=None):
        row = page.evaluate(OBSERVE, dict(backend=backend, installation=installation))
        assert row["highest"] == 1 and row["publisher"] == report["publisher"] and row["digest"] == report["digest"]
        report["steps"][label] = row
        print(backend, phase, label, row["state"], row.get("enabled"), flush=True)
        return row

    def select(allow=True, wrong=False, interrupt=False):
        if manager.is_hidden():
            click("apps-manage")
        for button, path in (("file", args.first), ("key", args.public)):
            with page.expect_file_chooser() as chooser:
                manager.locator("#package-" + button).click()
            chooser.value.set_files(dict(name="wrong.pub", mimeType="application/octet-stream", buffer=bytes(32))
                                    if wrong and button == "key" else path)
        if wrong:
            status.filter(has_text="Could not verify").wait_for()
            assert manager.locator("#package-approve").is_hidden()
            return
        manager.locator("#package-approve").wait_for()
        assert manager.locator("dd").all_text_contents()[1:] == [APP, "1", report["publisher"], report["digest"], "storage.app"]
        approve = manager.locator("#package-approve" if allow else "#package-deny-storage")
        if interrupt:
            with page.expect_worker(predicate=lambda w: w.url.endswith("/cavetto-spidermonkey-worker.js")):
                approve.click()
            row = record("interrupted", report["steps"]["disabled"]["id"])
            assert row["state"] == "activating" and row["retained"] and any(row["data"])
            return
        approve.click()
        status.filter(has_text="Installed.").wait_for(timeout=40000)
        close.click()
        node("apps-launch-0")

    def change(action, result, failure=None):
        if manager.is_hidden():
            click("apps-manage")
        manager.locator('#package-list [data-action="' + action + '"]').click()
        assert APP in manager.locator("dl").inner_text() and report["publisher"] in manager.locator("dl").inner_text()
        if failure:
            page.evaluate(FAULT, dict(backend=backend, cleanup=failure == "cleanup"))
        manager.locator("#package-confirm" if result else "#package-cancel").click()
        status.filter(has_text=result or "No changes made").wait_for()
        assert close.is_enabled()
        page.screenshot(path=args.out / (phase + "-" + action + "-" + (failure or ("ok" if result else "cancel")) + ".png"))

    def launch(expected, value):
        click("apps-launch-0")
        app.locator("#installed-permission").wait_for()
        frame = app.locator("iframe").element_handle().content_frame()
        view = frame, frame.evaluate_handle(snapshot)
        node("note-status", expected, view)
        assert node("note-input", frame=view)["value"] == value
        return view

    def permission(label):
        action = app.locator("#installed-permission")
        assert action.inner_text() == label + " private storage"
        action.click()
        action.click()
        app.wait_for(state="hidden")

    click("nav-apps")
    if phase == "install":
        select()
        view = launch("No saved note", "")
        click("note-input", view)
        page.keyboard.insert_text(NOTE)
        node("note-status", "Unsaved changes", view)
        click("save-note", view)
        node("note-status", "Saved locally", view)
        permission("Block")
        before = record("blocked")
        assert before["active"]["storage"] == "denied"
        change("delete", None)
        assert record("cancelled") == before
        unlock = page.evaluate_handle("""() => new Promise(resolve => {
          navigator.locks.request("cavetto-package-selection",
            () => new Promise(release => resolve(release)));
        })""")
        try:
            change("delete", "Close the running app")
            assert record("busy") == before
        finally:
            unlock.evaluate("release => release()")
            unlock.dispose()
        change("delete", "Could not confirm", "selection")
        assert record("write-failed") == before
        change("disable", "App disabled.")
        assert record("disabled")["enabled"] is False
        close.click()
        node("apps-status-0", "Disabled")
    elif phase == "restore":
        node("apps-status-0", "Disabled")
        initial = report["steps"]["disabled"]
        assert record("offline-disabled") == initial
        change("enable", "App enabled.")
        close.click()
        launch("UNSUPPORTED_CAPABILITY", "")
        app.locator("#installed-close").click()
        change("keep", "Private data kept.")
        old = initial["id"]
        kept = record("kept", old)
        assert kept["state"] == "uninstalled" and kept["retained"] and not any(kept["slots"]) and any(kept["data"])
        select(wrong=True)
        assert record("wrong-key", old) == kept
        select(allow=False, interrupt=True)
    elif phase == "resume":
        old = report["steps"]["disabled"]["id"]
        assert record("recovered", old) == report["steps"]["kept"]
        select(allow=False)
        new = record("reinstalled", old)
        assert new["id"] != old and not any(new["data"]) and new["active"]["storage"] == "denied"
        launch("UNSUPPORTED_CAPABILITY", "")
        permission("Allow")
        launch("Restored locally", NOTE)
        app.locator("#installed-close").click()
        change("delete", "Cleanup incomplete", "cleanup")
        row = record("cleanup-pending", new["id"])
        assert row["state"] == "uninstalled" and row["cleanup"] and any(row["data"])
        close.click()
    else:
        previous = report["steps"]["reinstalled"]["id"]
        assert record("offline-cleanup", previous)["cleanup"]
        change("retry", "Cleanup finished.")
        removed = record("deleted", previous)
        assert not any(removed["slots"] + removed["data"]) and not removed["cleanup"] and not removed["retained"]
        select()
        fresh = record("clean-install")["id"]
        assert fresh != previous
        launch("No saved note", "")
        app.locator("#installed-close").click()
        change("keep", "Private data kept.")
        change("delete", "Private data deleted.")
        purged = record("retained-deleted", fresh)
        assert not any(purged["data"] + purged["slots"]) and not purged["retained"]
    assert shell.issubset(set(page.workers))


def main():
    if not __debug__:
        raise RuntimeError("Enable assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("site", "first", "public", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--backend", choices=["opfs", "idb"], required=True)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    report = dict(backend=args.backend, steps={}, errors=[], workers=[], requests=[],
                  publisher=hashlib.sha256(args.public.read_bytes()).hexdigest(),
                  digest=hashlib.sha256(args.first.read_bytes()).hexdigest())
    assert report["publisher"] == "f6b4a88a08c94a3efadc4def230dfff80864baa348fd792558ce713a974dd436"
    assert report["digest"] == "b59c6d76ddf36c104772b831659e55d64018bb7628b9418a946191a7265d6b79"
    args.out.mkdir(parents=True)
    try:
        with tempfile.TemporaryDirectory() as profile, sync_playwright() as pw:
            def run(phase):
                with pw.chromium.launch_persistent_context(profile, offline=phase != "install",
                        executable_path=args.executable, viewport={"width":1200, "height":1080}) as context:
                    page = context.new_page()
                    for tab in context.pages:
                        if tab != page:
                            tab.close()
                    report["browser"] = context.browser.version
                    try:
                        exercise(page, origin, args, report, phase)
                    except Exception:
                        page.screenshot(path=args.out / ("failure-" + phase + ".png"))
                        raise
                    page.close()
            with product.serve(args.site, report["requests"]) as origin:
                run("install")
            run("restore")
            run("resume")
            run("delete")
        assert not report["errors"] and not any(r.startswith("/bridge") for r in report["requests"])
        report["passed"] = True
    finally:
        (args.out / "lifecycle.json").write_text(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
