"""Verified Notes first frame, interrupted upgrade and offline selection recovery."""
import argparse
from functools import cache
import hashlib
import json
from pathlib import Path
import runpy
import shutil
import tempfile
from urllib.parse import urlsplit

import signed_notes


@cache
def browser_product():
    return runpy.run_path(str(Path(__file__).with_name("run-web-product.py")))


RECORD = """async () => {
  let d;
  if (typeof navigator.storage.getDirectory === "function") {
    let dir = await navigator.storage.getDirectory();
    for (const name of ["cavetto-foundation", "system", "packages", "org.example.notes"])
      dir = await dir.getDirectoryHandle(name);
    d = JSON.parse(await (await (await dir.getFileHandle("selection.json")).getFile()).text());
  } else {
    const request = indexedDB.open("cavetto-foundation");
    const db = await new Promise((resolve, reject) => {
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    try {
      const read = db.transaction("state").objectStore("state").get("system/packages/org.example.notes/selection.json");
      d = await new Promise((resolve, reject) => {
        read.onsuccess = () => resolve(read.result);
        read.onerror = () => reject(read.error);
      });
    } finally { db.close(); }
  }
  if (!d) throw Error("Missing signed Notes selection");
  return {state:d.state, highest:d.highest, active:d.active, publisher:d.publisher,
    candidate:d.candidate && {epoch:d.candidate.epoch, version:d.candidate.version}};
}"""

ACCESS_STATUS = """({snapshot, after, expected}) => {
  const revision = snapshot.sceneRevision, frame = snapshot.frameSeq;
  if (!Number.isSafeInteger(revision) || !Number.isSafeInteger(frame) || frame < 1 || revision < 1) return false;
  if (after && (snapshot.generation !== after.generation || frame <= after.frameSeq ||
      revision < after.sceneRevision || (expected === "unavailable" && revision === after.sceneRevision))) return false;
  const names = [], nodes = [snapshot.gcp?.root];
  while (nodes.length) {
    const n = nodes.pop();
    if (!n) continue;
    if (n.bounds?.width > 0 && n.bounds?.height > 0) names.push(n.name);
    nodes.push(...(n.children || []));
  }
  const states = {allowed:"Storage allowed", blocked:"Access blocked",
    unavailable:"Could not verify access. Close the app and try again."};
  return Object.hasOwn(states, expected) && names.includes(states[expected]) &&
    Object.values(states).filter(label => names.includes(label)).length === 1;
}"""

ACCESS_SNAPSHOT = """async () => {
  const {cavetto_web_snapshot} = await import("/pkg/cavetto_rune_web_host.js");
  return JSON.parse(cavetto_web_snapshot(true));
}"""

ACCESS_READ_FAULT = """backend => {
  const proto = backend === "opfs" ? FileSystemFileHandle.prototype : IDBObjectStore.prototype;
  const method = backend === "opfs" ? "getFile" : "get";
  const original = proto[method];
  proto[method] = function(...args) {
    const selected = backend === "opfs" ? this.name === "selection.json"
      : this.name === "state" && args[0] === "system/packages/org.example.notes/selection.json";
    if (selected) {
      proto[method] = original;
      throw new DOMException("Read blocked", "NotReadableError");
    }
    return original.apply(this, args);
  };
}"""

ACCESS_WRITE_GATE = """backend => {
  const entered = Promise.withResolvers();
  let release;
  if (backend === "opfs") {
    const proto = FileSystemFileHandle.prototype, original = proto.createWritable;
    const resume = Promise.withResolvers();
    release = resume.resolve;
    proto.createWritable = async function(...args) {
      if (this.name === "selection.json") {
        proto.createWritable = original;
        entered.resolve();
        if (await resume.promise) throw new DOMException("Test write failure", "QuotaExceededError");
      }
      return original.apply(this, args);
    };
  } else {
    const proto = IDBObjectStore.prototype, original = proto.put;
    proto.put = function(...args) {
      if (this.name !== "state" || args[1] !== "system/packages/org.example.notes/selection.json")
        return original.apply(this, args);
      proto.put = original;
      const result = original.apply(this, args), store = this, transaction = this.transaction;
      let released = false, failure = false;
      release = fail => { failure = fail; released = true; };
      // Keep the genuine transaction open with genuine requests. The final
      // abort rolls back its real put; no store result or record is fabricated.
      function keepAlive() {
        const request = store.get(args[1]);
        request.onsuccess = () => {
          if (!released) keepAlive();
          else if (failure) transaction.abort();
        };
      }
      keepAlive();
      entered.resolve();
      return result;
    };
  }
  return {entered:entered.promise, resume:fail => release(fail)};
}"""


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_access(page, click, report, backend):
    """Gate real selection I/O after a signed install, preserving backend atomicity."""
    click("nav-settings")
    click("settings-open-privacy")
    click("settings-private-storage")
    dialog = page.locator("#installed-app")
    confirm = dialog.locator("#installed-permission")
    cancel = dialog.locator("#installed-cancel")
    close = dialog.locator("#installed-close")
    status = dialog.locator("[role=status]")
    initial = page.evaluate(RECORD)
    report["changes"] = []
    def frame():
        data = page.evaluate(ACCESS_SNAPSHOT)
        return {key: data[key] for key in ("generation", "sceneRevision", "frameSeq")}

    def check_status(expected, after=None):
        wait = """async args => {
          const {cavetto_web_snapshot} = await import("/pkg/cavetto_rune_web_host.js");
          const snapshot = JSON.parse(cavetto_web_snapshot(true));
          return (""" + ACCESS_STATUS + """)({...args, snapshot});
        }"""
        page.wait_for_function(wait, arg={"expected": expected, "after": after}, timeout=8000)
        report.setdefault("accessFrames", []).append({"expected": expected, **frame()})


    # Verify a live grant, then interrupt a refresh without changing any policy.
    initial_frame = frame()
    click("access-storage-0")
    confirm.wait_for()
    assert confirm.inner_text() == "Block private storage"
    close.click()
    dialog.wait_for(state="hidden")
    check_status("allowed", initial_frame)
    granted_frame = frame()
    page.evaluate(ACCESS_READ_FAULT, backend)
    click("access-storage-0")
    status.filter(has_text="Could not verify access").wait_for()
    assert confirm.is_hidden() and cancel.is_hidden()
    close.click()
    dialog.wait_for(state="hidden")
    check_status("unavailable", granted_frame)
    page.wait_for_function("() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))")
    check_status("unavailable", granted_frame)
    assert page.evaluate(RECORD) == initial
    report["failedRefreshKeptPolicy"] = True
    for before, after, fail in (("granted", "denied", True), ("granted", "denied", False),
                                ("denied", "granted", True), ("denied", "granted", False)):
        click("access-storage-0")
        confirm.wait_for()
        label = "Block" if before == "granted" else "Allow"
        assert confirm.inner_text() == label + " private storage"
        confirm.click()
        cancel.click()
        assert confirm.inner_text() == label + " private storage"
        assert page.evaluate(RECORD)["active"]["storage"] == before
        # A one-shot barrier on the browser API, with no changes to product code.
        check_status("allowed" if before == "granted" else "blocked")
        before_write_frame = frame()
        gate = page.evaluate_handle(ACCESS_WRITE_GATE, backend)
        confirm.click()
        confirm.click()
        gate.evaluate("gate => Promise.race([gate.entered, new Promise((_, reject) => "
                      "setTimeout(() => reject(Error('No selection write')), 5000))])")
        pending_read = None
        try:
            page.keyboard.press("Escape")
            assert dialog.is_visible() and close.is_disabled()
            assert cancel.is_hidden() and confirm.is_hidden()
            pending = status.inner_text()
            assert label + "ing private storage…" in pending
            # A click already queued when the confirmation was accepted must
            # not bring the previous controls or the previous grant back.
            cancel.dispatch_event("click")
            assert cancel.is_hidden() and confirm.is_hidden() and status.inner_text() == pending
            if backend == "opfs":
                assert page.evaluate(RECORD)["active"]["storage"] == before
            else:
                pending_read = page.evaluate_handle("() => { const read = (" + RECORD + """)();
                  let settled = false;
                  read.then(() => {settled = true;}, () => {settled = true;});
                  return {read, settled:() => settled};
                }""")
                page.evaluate("() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))")
                assert pending_read.evaluate("p => !p.settled()"), "An independent reader observed an open write transaction"
                report["pendingReadIsolation"] = True
        finally:
            gate.evaluate("(gate, fail) => gate.resume(fail)", fail)
            gate.dispose()
        if pending_read is not None:
            try:
                pending = pending_read.evaluate("async p => await p.read")
                assert pending["active"]["storage"] == (before if fail else after)
            finally:
                pending_read.dispose()
        if fail:
            status.filter(has_text="Could not confirm the change").wait_for()
            assert close.is_enabled() and cancel.is_hidden() and confirm.is_hidden()
            close.click()
        dialog.wait_for(state="hidden")
        check_status("unavailable" if fail else "allowed" if after == "granted" else "blocked", before_write_frame)
        result = page.evaluate(RECORD)
        expected = before if fail else after
        assert result == {**initial, "active": {**initial["active"], "storage": expected}}
        report["changes"].append(dict(before=before, pending=pending, failed=fail, stored=expected))


def run(args, pw, profile, origin, mode, report):
    offline = mode != "install"
    with pw.chromium.launch_persistent_context(profile, executable_path=args.executable,
            offline=offline, viewport={"width":1170, "height":960}) as context:
        if args.backend == "idb":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page = context.new_page()
        for tab in context.pages:
            if tab != page:
                tab.close()
        report["browser"] = context.browser.version
        page.on("pageerror", lambda error: report["errors"].append(str(error)))
        page.on("worker", lambda worker: report["workers"].append(urlsplit(worker.url).path))
        response = page.goto(origin, wait_until="domcontentloaded")
        assert response.ok and response.from_service_worker == offline
        page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=60000)
        assert page.is_hidden("#startup") and not page.locator("#cavetto-preview-hud").count()
        page.wait_for_function("() => !!navigator.serviceWorker.controller")
        snapshot = page.evaluate_handle("async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
        original = set(page.workers)
        assert len(original) == 8

        def node(key, text=""):
            handle = page.wait_for_function(browser_product()["LOOKUP"], arg=dict(snapshot=snapshot, id=key, text=text, after=0))
            try:
                return handle.json_value()
            finally:
                handle.dispose()

        def click(key):
            b = node(key)["bounds"]
            xy = [b["x"] + b["width"]/2, b["y"] + b["height"]/2]
            assert page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", xy)
            page.evaluate("() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))")
            page.mouse.click(*xy)

        def check(label, version, highest, state="stable"):
            item = page.evaluate(RECORD)
            report[label] = item
            assert item["publisher"] == sha(args.public)
            assert (item["state"], item["highest"]) == (state, highest)
            active = item["active"]
            assert active["version"] == version and active["digest"] == sha(args.first if version == 1 else args.update)
            assert min(active[k] for k in ("frame", "epoch", "revision")) > 0
            assert (item["candidate"] is None) == (state == "stable")
            return active

        def select(version, interrupt=False):
            click("apps-manage")
            package = args.first if version == 1 else args.update
            for selector, path in [("#package-file", package), ("#package-key", args.public)]:
                with page.expect_file_chooser() as picker:
                    page.locator(selector).click()
                picker.value.set_files(path)
            page.locator("#package-approve").wait_for(timeout=20000)
            fields = page.locator("#package-review dd").all_text_contents()
            assert fields[1:] == ["org.example.notes", str(version), sha(args.public), sha(package), "storage.app"]
            assert fields[0].strip() and (not args.ecosystem or fields[0] == "Cavetto 笔记")
            page.screenshot(path=args.out / f"consent-{mode}-{version}.png")
            with page.expect_worker(predicate=lambda w: w.url.endswith("/cavetto-spidermonkey-worker.js")):
                page.locator("#package-approve").click()
            if interrupt:
                prior = check("interrupted", 1, 3, "activating")
                assert prior == report["first"]["active"] and len(page.workers) == 9
                candidate = report["interrupted"]["candidate"]
                assert candidate["version"] == 3 and candidate["epoch"] != prior["epoch"]
                return
            page.locator("#package-review [role=status]").filter(has_text="Installed.").wait_for(timeout=35000)
            active = check("first" if version == 1 else "updated", version, version)
            for tick in range(400):
                if set(page.workers) == original:
                    break
                page.wait_for_timeout(25)
            report[f"workers{version}"] = dict(waitedMs=tick*25, remaining=len(page.workers),
                lost=[w.url for w in original - set(page.workers)],
                extra=[w.url for w in set(page.workers) - original])
            assert set(page.workers) == original, report[f"workers{version}"]
            frame = page.locator("#package-review iframe").element_handle().content_frame()
            data = frame.evaluate("async () => JSON.parse((await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot(true))")
            assert data["generation"] == active["epoch"] and data["sceneRevision"] == active["revision"]
            assert data["frameSeq"] >= active["frame"] and data["nodeCount"] > 0
            controls = {}
            stack = [data["gcp"]["root"]]
            while stack:
                current = stack.pop()
                if current.get("bounds") and current.get("name"):
                    controls[current["id"]] = current["name"]
                stack.extend(current.get("children", []))
            assert f"Notebook release {version}" in controls.values() and "note-input" in controls
            report[f"frame{version}"] = dict(controls=controls, frame=data["frameSeq"], nodes=data["nodeCount"])
            page.screenshot(path=args.out / f"painted-{version}.png")
            page.locator("#package-close").click()
            node("apps-info-0")

        try:
            click("nav-apps")
            if mode == "install":
                select(1)
                if args.access_only:
                    check_access(page, click, report, args.backend)
                    assert set(page.workers) == original
                    return
                select(3, interrupt=True)
            elif mode == "recover":
                assert check("recovered", 1, 3) == report["first"]["active"]
                node("apps-info-0")
                page.screenshot(path=args.out / "offline-recovery.png")
                select(3)
                assert report["updated"]["active"]["epoch"] != report["interrupted"]["candidate"]["epoch"]
            else:
                assert check("reopened", 3, 3) == report["updated"]["active"]
                node("apps-info-0")
                click("nav-home")
                node("home")
                click("nav-reader")
                node("article-title", "Save a story")
                assert set(page.workers) == original
                page.screenshot(path=args.out / "reader.png")
        except Exception:
            page.screenshot(path=args.out / f"failure-{mode}.png")
            raise
        page.close()


def main():
    from playwright.sync_api import sync_playwright

    if not __debug__:
        raise RuntimeError("Enable Python assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("site", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--update", type=Path)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    parser.add_argument("--access-only", action="store_true", help="Exercise storage changes after v1 install")
    parser.add_argument("--backend", choices=["opfs", "idb"], default="opfs")
    signed_notes.arguments(parser)
    args = parser.parse_args()
    signed_notes.verified(parser, args, upgrade=not args.access_only)
    args.out.mkdir(parents=True)
    report = dict(errors=[], workers=[], requests=[], backend=args.backend, reviewSHA256=sha(args.site / "package-review.js"))
    try:
        with tempfile.TemporaryDirectory() as profile, sync_playwright() as pw:
            with browser_product()["serve"](args.site, report["requests"]) as origin:
                run(args, pw, profile, origin, "install", report)
            if not args.access_only:
                run(args, pw, profile, origin, "recover", report)
                run(args, pw, profile, origin, "reopen", report)
        assert not report["errors"] and not any(r.startswith("/bridge") for r in report["requests"])
        report["passed"] = True
    finally:
        (args.out / "trial.json").write_text(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
