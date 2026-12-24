#!/usr/bin/env python3
"""Verify read-only save recovery on a packaged site with disposable Chromium profiles."""
import argparse
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import tempfile

from playwright.sync_api import sync_playwright

product = importlib.import_module("run-web-product")
StaticCanvas = importlib.import_module("run-web-article-pair").StaticCanvas
INTENT = {"folder": "Documents", "bytes": len(product.EXPORT), "sha256": product.DIGEST,
          "result": {"status": "unknown"}}

# Fail only the first read of the committed export. Watch the real storage
# calls from document start, including attempts to replay a conflicting write.
PROBE = """(() => {
  const target = "%s";
  const probe = window.saveProbe = {writes:[], versionWrites:[], faults:0};
  function watch(proto, method, key) {
    const original = proto[method];
    proto[method] = function(...args) {
      const name = key.call(this, args);
      if (name === target || name === "last-save.json") {
        if (method === "getFile" || method === "get") {
          if (probe.armed && name === target && probe.writes.includes(target)) {
            probe.armed = false;
            probe.faults++;
            throw new DOMException("Read-back fault", "NotReadableError");
          }
        } else probe.writes.push(name);
      }
      return original.apply(this, args);
    };
  }
  for (const method of ["getFile", "createWritable"])
    watch(FileSystemFileHandle.prototype, method, function() { return this.name; });
  watch(FileSystemDirectoryHandle.prototype, "removeEntry", args => args[0]);
  for (const method of ["get", "put", "add", "delete"])
    watch(IDBObjectStore.prototype, method, function(args) {
      const path = String(args[method === "add" || method === "put" ? 1 : 0]);
      // The atomic publication updates two stores. A version lookup must
      // never consume the one-shot fault intended for the actual file.
      if (this.name === "state" && path === "system/home-versions/%s") {
        if (method !== "get") probe.versionWrites.push(method);
        return null;
      }
      return path.split("/").pop();
    });
})();""" % (Path(product.SAVED).name, product.SAVED)

JOURNAL = """async record => {
  const library = await (await import("/cavetto-foundation.js")).openLibrary();
  try {
    if (record) await library.store("last-save.json", record);
    return await library.read("last-save.json", null);
  } finally { library.close?.(); }
}"""


# Edit only the disposable export, outside the save workflow.
EDIT = """async ([path, bytes]) => {
  const name = "cavetto-foundation";
  if (navigator.storage.getDirectory) {
    const [folder, file] = path.split("/");
    let dir = await navigator.storage.getDirectory();
    for (const part of [name, "home", folder]) dir = await dir.getDirectoryHandle(part);
    if (!bytes) return dir.removeEntry(file);
    const writer = await (await dir.getFileHandle(file)).createWritable();
    await writer.write(new Uint8Array(bytes));
    return writer.close();
  }
  const db = await new Promise((resolve, reject) => {
    const req = indexedDB.open(name);
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  try {
    await new Promise((resolve, reject) => {
      const tx = db.transaction("files", "readwrite");
      const files = tx.objectStore("files");
      if (bytes) files.put(new Uint8Array(bytes).buffer, path);
      else files.delete(path);
      tx.oncomplete = resolve;
      tx.onabort = () => reject(tx.error);
    });
  } finally { db.close(); }
}"""


def exercise(pw, args, storage, origin, profile, out):
    report = {"storage": storage, "clicks": [], "checks": {},
              "hostSHA256": hashlib.sha256((args.site / "cavetto-foundation.js").read_bytes()).hexdigest()}
    out.mkdir()
    for restart in (False, True):
        context = pw.chromium.launch_persistent_context(
            profile, executable_path=args.executable, viewport={"width": 1152, "height": 1040})
        if storage == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        report["browser"] = context.browser.version
        context.add_init_script(PROBE)
        page = context.pages[0]

        def open_site():
            page.goto(origin, wait_until="domcontentloaded")
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            assert page.is_hidden("#startup"), page.inner_text("#status")
            canvas = StaticCanvas(context, report)
            canvas.node("home")
            return canvas

        def check(view, step, expected, journal, contents=product.EXPORT):
            view.node("file-storage", storage)
            receipt = json.loads(view.node("file-receipt")[0]["value"])
            probe = page.evaluate("window.saveProbe")
            record = page.evaluate(JOURNAL)
            report["checks"][step] = dict(receipt=receipt, probe=probe, journal=record)
            assert record == journal, record
            assert receipt == expected, (step, receipt, expected)
            if restart:
                assert probe == {"writes": [], "versionWrites": [], "faults": 0}, probe
            else:
                assert probe["faults"] == 1 and probe["writes"].count(Path(product.SAVED).name) == 1, probe
                assert probe["versionWrites"] == (["put"] if storage == "IndexedDB" else []), probe
            actual = page.evaluate("""async path => {
              const library = await (await import("/cavetto-foundation.js")).openLibrary();
              try {
                if (!(await library.list()).includes(path)) return null;
                return Array.from(new Uint8Array(await library.readHome(path, 262144)));
              } finally { library.close?.(); }
            }""", product.SAVED)
            assert actual == (list(contents) if contents is not None else None), step

        def reopen(step, expected, journal, contents=product.EXPORT):
            view = open_site()
            view.click("nav-files", "file-receipt")
            check(view, step, expected, journal, contents)
            return view

        try:
            if not restart:
                view = open_site()
                view.click("nav-reader", "article-title")
                view.click("reader-source-menu", "reader-open-feed")
                view.click("reader-open-feed", "reader-feed-status", "Local feed saved",
                           files={"name": "test.xml", "mimeType": "application/xml", "buffer": product.RSS})
                view.click("reader-source-menu", "article-title", "Spring")
                view.click("article-next", "article-title", "Autumn")
                view.click("collect", "board-title", "Autumn")
                view.click("save-as", "picker-title", "Autumn")
                page.evaluate("window.saveProbe.armed = true")
                view.click("save-documents", "file-receipt", "Save unconfirmed")
                check(view, "fault", {"status": "unknown"}, INTENT)
                page.wait_for_function("() => Boolean(navigator.serviceWorker.controller)", timeout=45000)
                continue
            recovered = dict(status="recovered", file=product.SAVED, bytes=len(product.EXPORT), sha256=product.DIGEST)
            view = reopen("reopened", recovered, INTENT)
            # A real second confirmation conflicts even when every byte matches.
            view.click("nav-board", "board-title", "Autumn")
            view.click("save-as", "picker-title", "Autumn")
            conflict = {"status": "conflict", "file": product.SAVED}
            assert json.loads(view.click("save-documents", "file-receipt", "exists")["value"]) == conflict
            reopen("conflict", conflict, dict(INTENT, result=conflict))

            unknown = {"status": "unknown"}
            for step, journal, expected in [
                ("interrupted", dict(INTENT, result=None), recovered),
                ("cancelled", dict(INTENT, result={"status": "cancelled"}), {"status": "cancelled"}),
                ("failed", dict(INTENT, result={"status": "failed"}), {"status": "failed"}),
                ("malformed", dict(INTENT, result=dict(unknown, file="other")), unknown),
                ("wrong-size", dict(INTENT, bytes=len(product.EXPORT) + 1), unknown),
            ]:
                page.evaluate(JOURNAL, journal)
                reopen(step, expected, journal)
            page.evaluate(JOURNAL, INTENT)
            changed = b"X" + product.EXPORT[1:]
            page.evaluate(EDIT, [product.SAVED, list(changed)])
            reopen("edited", unknown, INTENT, changed)
            page.evaluate(EDIT, [product.SAVED, None])
            reopen("deleted", unknown, INTENT, None)
        except Exception:
            page.screenshot(path=out / "first-failure.png")
            raise
        finally:
            page.close()
            context.close()
            (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"])
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    with sync_playwright() as pw, product.serve(args.site, []) as origin:
        for backend in ([args.storage] if args.storage else ["OPFS", "IndexedDB"]):
            with tempfile.TemporaryDirectory() as profile:
                exercise(pw, args, backend, origin, profile, args.out / backend)
                print(backend, "verified")
