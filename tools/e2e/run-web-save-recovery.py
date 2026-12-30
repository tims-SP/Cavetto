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

from book_fixture import plain_text_revision

product = importlib.import_module("run-web-product")
StaticCanvas = importlib.import_module("run-web-article-pair").StaticCanvas
INTENT = {"folder": "Documents", "bytes": len(product.EXPORT), "sha256": product.DIGEST,
          "result": {"status": "unknown"}}

BOOK = "Imports/recovery.txt"
PASSAGE = "The boat returns."
TXT = (PASSAGE + "\n").encode()
EXCERPT = (f"{PASSAGE}\n\n— {BOOK} · {BOOK} · passage 1\n"
           f"Source revision: {plain_text_revision(BOOK, TXT)}\n").encode()


def collect_excerpt(view):
    view.click("nav-files", "files-import")
    view.click("files-import", "files-import-status", "Imported",
               files={"name": Path(BOOK).name, "mimeType": "text/plain", "buffer": TXT})
    view.click("nav-books", "book-import")
    view.click("book-import", "book-passage", PASSAGE)
    view.click("book-excerpt", "book-excerpt-text", PASSAGE)
    view.click("nav-apps", "provider-books_collect-status", "Not allowed")
    view.click("provider-books_collect-allow", "provider-books_collect-confirm")
    view.click("provider-books_collect-confirm", "provider-books_collect-status", "Allowed")
    view.click("nav-books", "book-collect")
    view.click("book-collect", "board-title", BOOK)
    view.click("board-excerpt-read", "board-excerpt-text", PASSAGE)


# Fail only the first read of the committed export. Watch the real storage
# calls from document start, including attempts to replay a conflicting write.
PROBE = """(() => {
  const target = "%s";
  const article = target.replace(/^excerpt-/, "article-");
  const probe = window.saveProbe = {writes:[], versionWrites:[], faults:0};
  function watch(proto, method, key) {
    const original = proto[method];
    proto[method] = function(...args) {
      const name = key.call(this, args);
      if (name === target || name === article || name === "last-save.json") {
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
      if (this.name === "state" && path.startsWith("system/home-versions/") &&
          [target, article].includes(path.split("/").pop())) {
        if (method !== "get") probe.versionWrites.push(method);
        return null;
      }
      return path.split("/").pop();
    });
})();"""

JOURNAL = """async record => {
  const library = await (await import("/cavetto-foundation.js")).openLibrary();
  try {
    if (record) await library.store("last-save.json", record);
    return await library.read("last-save.json", null);
  } finally { library.close?.(); }
}"""


# Edit only the disposable export, outside the save workflow.
EDIT = """async ([path, bytes, create = false]) => {
  const name = "cavetto-foundation";
  if (navigator.storage.getDirectory) {
    const [folder, file] = path.split("/");
    let dir = await navigator.storage.getDirectory();
    for (const part of [name, "home", folder]) dir = await dir.getDirectoryHandle(part);
    if (!bytes) return dir.removeEntry(file);
    const writer = await (await dir.getFileHandle(file, {create})).createWritable();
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
      if (create) files.add(new Uint8Array(bytes).buffer, path);
      else if (bytes) files.put(new Uint8Array(bytes).buffer, path);
      else files.delete(path);
      tx.oncomplete = resolve;
      tx.onabort = () => reject(tx.error);
    });
  } finally { db.close(); }
}"""


def read_export(page, path):
    return page.evaluate("""async path => {
      const library = await (await import("/cavetto-foundation.js")).openLibrary();
      try {
        if (!(await library.list()).includes(path)) return null;
        return Array.from(new Uint8Array(await library.readHome(path, 262144)));
      } finally { library.close?.(); }
    }""", path)


def exercise(pw, args, storage, origin, profile, out, *, excerpt=False):
    body, path, intent = product.EXPORT, product.SAVED, INTENT
    title, button = "Autumn", "save-documents"
    viewport = {"width": 1152, "height": 1040}
    if excerpt:
        body = EXCERPT
        digest = hashlib.sha256(body).hexdigest()
        path = f"Archive/excerpt-{digest[:16]}.txt"
        intent = dict(folder="Archive", kind="excerpt", sha256=digest, bytes=len(body), result={"status": "unknown"})
        title, button = BOOK, "save-archive"
        viewport = {"width": 1400, "height": 1500}
    decoy = None
    report = {"storage": storage, "clicks": [], "checks": {},
              "hostSHA256": hashlib.sha256((args.site / "cavetto-foundation.js").read_bytes()).hexdigest()}
    out.mkdir()
    for restart in (False, True):
        context = pw.chromium.launch_persistent_context(
            profile, executable_path=args.executable, viewport=viewport)
        if storage == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        report["browser"] = context.browser.version
        context.add_init_script(PROBE % Path(path).name)
        page = context.pages[0]

        def open_site():
            page.goto(origin, wait_until="domcontentloaded")
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            assert page.is_hidden("#startup"), page.inner_text("#status")
            canvas = StaticCanvas(context, report)
            canvas.node("home")
            return canvas

        def check(view, step, expected, journal, contents=body):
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
                assert probe["faults"] == 1 and probe["writes"].count(Path(path).name) == 1, probe
                assert probe["versionWrites"] == (["put"] if storage == "IndexedDB" else []), probe
            actual = read_export(page, path)
            assert actual == (list(contents) if contents is not None else None), step
            if decoy:
                assert read_export(page, decoy) == list(body), step
                report["checks"][step]["decoy"] = decoy

        def reopen(step, expected, journal, contents=body):
            view = open_site()
            view.click("nav-files", "file-receipt")
            check(view, step, expected, journal, contents)
            return view

        try:
            if not restart:
                view = open_site()
                if excerpt:
                    collect_excerpt(view)
                else:
                    view.click("nav-reader", "article-title")
                    view.click("reader-source-menu", "reader-open-feed")
                    view.click("reader-open-feed", "reader-feed-status", "Local feed saved",
                               files={"name": "test.xml", "mimeType": "application/xml", "buffer": product.RSS})
                    view.click("reader-source-menu", "article-title", "Spring")
                    view.click("article-next", "article-title", "Autumn")
                    view.click("collect", "board-title", "Autumn")
                view.click("save-as", "picker-title", title)
                page.evaluate("window.saveProbe.armed = true")
                view.click(button, "file-receipt", "Save unconfirmed")
                check(view, "fault", {"status": "unknown"}, intent)
                page.wait_for_function("() => Boolean(navigator.serviceWorker.controller)", timeout=45000)
                continue
            recovered = dict(status="recovered", file=path, bytes=len(body), sha256=intent["sha256"])
            view = reopen("reopened", recovered, intent)
            # A real second confirmation conflicts even when every byte matches.
            view.click("nav-board", "board-title", title)
            view.click("save-as", "picker-title", title)
            conflict = {"status": "conflict", "file": path}
            assert json.loads(view.click(button, "file-receipt", "exists")["value"]) == conflict
            reopen("conflict", conflict, dict(intent, result=conflict))

            unknown = {"status": "unknown"}
            for step, journal, expected in [
                ("interrupted", dict(intent, result=None), recovered),
                ("cancelled", dict(intent, result={"status": "cancelled"}), {"status": "cancelled"}),
                ("failed", dict(intent, result={"status": "failed"}), {"status": "failed"}),
                ("malformed", dict(intent, result=dict(unknown, file="other")), unknown),
                ("wrong-size", dict(intent, bytes=len(body) + 1), unknown),
            ]:
                page.evaluate(JOURNAL, journal)
                reopen(step, expected, journal)
            if excerpt:
                # Fixture edits only in this disposable profile. Old successful
                # receipts identify the exact excerpt even without a kind.
                saved = dict(recovered, status="saved")
                legacy = dict(intent, result=saved)
                del legacy["kind"]
                page.evaluate(JOURNAL, legacy)
                reopen("legacy-excerpt", saved, legacy)

                # An identical article in the same directory must neither
                # override the recorded kind nor rescue a missing excerpt.
                decoy = path.replace("/excerpt-", "/article-")
                assert read_export(page, decoy) is None
                page.evaluate(EDIT, [decoy, list(body), True])
                for step, journal, expected in [
                    ("same-bytes", intent, recovered),
                    ("bad-kind", dict(intent, kind="invalid"), unknown),
                    ("wrong-target", dict(intent, result=dict(saved, file=decoy)), unknown),
                ]:
                    page.evaluate(JOURNAL, journal)
                    reopen(step, expected, journal)
            page.evaluate(JOURNAL, intent)
            changed = b"X" + body[1:]
            page.evaluate(EDIT, [path, list(changed)])
            reopen("edited", unknown, intent, changed)
            page.evaluate(EDIT, [path, None])
            reopen("deleted", unknown, intent, None)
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
    parser.add_argument("--excerpt", action="store_true",
                        help="Also check an Archive excerpt in a separate profile")
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    with sync_playwright() as pw, product.serve(args.site, []) as origin:
        for backend in ([args.storage] if args.storage else ["OPFS", "IndexedDB"]):
            with tempfile.TemporaryDirectory() as profile:
                exercise(pw, args, backend, origin, profile, args.out / backend)
                print(backend, "verified")
            if args.excerpt:
                with tempfile.TemporaryDirectory() as profile:
                    exercise(pw, args, backend, origin, profile, args.out / (backend + "-excerpt"), excerpt=True)
                    print(backend, "excerpt verified")
