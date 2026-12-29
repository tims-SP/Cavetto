#!/usr/bin/env python3
"""Exercise Board write failures and restarts on a packaged Web site (FTR-ECO-003)."""
import argparse
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import tempfile
from xml.etree import ElementTree

from playwright.sync_api import sync_playwright

product = importlib.import_module("run-web-product")
StaticCanvas = importlib.import_module("run-web-article-pair").StaticCanvas
TITLE = "Save a story for later"

# Watch only the disposable Board index. Interrupt a real pending OPFS write
# or IndexedDB transaction at the request of the next failing UI step.
PROBE = """(() => {
  const probe = window.boardProbe = {writes:0, faults:0, removals:0};
  function fault() {
    probe.writes++;
    if (!probe.armed) return false;
    probe.armed = false;
    probe.faults++;
    return true;
  }
  const create = FileSystemFileHandle.prototype.createWritable;
  FileSystemFileHandle.prototype.createWritable = async function(...args) {
    const stream = await create.apply(this, args);
    if (this.name === "board.json" && fault()) stream.close = async () => {
      await stream.abort();
      throw new DOMException("Board write failed", "QuotaExceededError");
    };
    return stream;
  };
  const remove = FileSystemDirectoryHandle.prototype.removeEntry;
  FileSystemDirectoryHandle.prototype.removeEntry = function(name, ...args) {
    if (name === "board.json") probe.removals++;
    return remove.call(this, name, ...args);
  };
  const index = "sandboxes/staging-board/business/board.json";
  const drop = IDBObjectStore.prototype.delete;
  IDBObjectStore.prototype.delete = function(key) {
    if (key === index) probe.removals++;
    return drop.call(this, key);
  };
  const put = IDBObjectStore.prototype.put;
  IDBObjectStore.prototype.put = function(value, key) {
    const request = put.apply(this, arguments);
    if (key === index && fault()) this.transaction.abort();
    return request;
  };
})();"""

# Distinguish absence from an unreadable, previously existing empty index.
INDEX = """async seedEmpty => {
  const key = "board.json";
  if (navigator.storage.getDirectory) {
    let dir = await navigator.storage.getDirectory();
    for (const part of ["cavetto-foundation", "sandboxes", "staging-board", "business"])
      dir = await dir.getDirectoryHandle(part);
    try {
      const handle = await dir.getFileHandle(key);
      if (seedEmpty) await (await handle.createWritable()).close();
      return await (await handle.getFile()).text();
    } catch (error) {
      if (error.name !== "NotFoundError") throw error;
      return null;
    }
  }
  const library = await (await import("/cavetto-foundation.js")).openLibrary();
  try {
    if (seedEmpty) await library.store(key, "");
    const value = await library.read(key);
    return value !== null && typeof value === "object" ? JSON.stringify(value) : value;
  } finally { library.close(); }
}"""


REPLACE = """async value => {
  const library = await (await import("/cavetto-foundation.js")).openLibrary();
  try { await library.store("board.json", value); }
  finally { library.close?.(); }
}"""


def fail_add(view):
    page = view.page
    bounds = view.node("collect")[0]["bounds"]
    rect = page.locator("canvas[data-rune-canvas]").bounding_box()
    point = [rect["x"] + bounds["x"] + bounds["width"] / 2, rect["y"] + bounds["y"] + bounds["height"] / 2]
    page.evaluate("boardProbe.armed = true")
    page.mouse.click(*point)
    view.node("shell-status", "Board changed or is unreadable")
    assert page.evaluate("boardProbe.faults") == 1
    view.report["clicks"].append({"id": "collect", "point": point, "result": "write failed"})


def exercise(pw, args, origin, backend, profile):
    out = args.out / backend
    out.mkdir()
    report = {"backend": backend, "clicks": [], "checks": {},
              "sha256": hashlib.sha256((args.site / "cavetto-foundation.js").read_bytes()).hexdigest()}
    article = ElementTree.parse(args.site / "welcome.xml").find("./channel/item")
    export = TITLE + "\n\n" + article.findtext("description") + "\n"
    digest = hashlib.sha256(export.encode()).hexdigest()
    for phase in (("first-failure",) if not args.existing_only else ()) + ( "add", "update-failure", "external-add", "external-remove", "existing-empty", "retry-empty"):
        if args.phases and phase not in args.phases.split(","):
            continue
        context = pw.chromium.launch_persistent_context(
            profile, executable_path=args.executable, viewport={"width": 1440, "height": 1120})
        if backend == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        context.add_init_script(PROBE)
        report["browser"] = context.browser.version
        page = context.pages[0]
        record = report["checks"][phase] = {}
        try:
            page.goto(origin)
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            assert page.is_hidden("#startup"), page.inner_text("#status")
            view = StaticCanvas(context, report)
            view.node("home")
            assert page.evaluate("boardProbe") == {"writes": 0, "faults": 0, "removals": 0}
            record["before"] = page.evaluate(INDEX, False)
            if phase == "first-failure":
                view.node("board-empty")
                assert record["before"] is None
                view.click("nav-reader", "article-title", TITLE)
                fail_add(view)
                assert page.evaluate(INDEX, False) is None
                assert page.evaluate("boardProbe.removals") == int(backend == "OPFS")
                page.wait_for_function("() => Boolean(navigator.serviceWorker.controller)", timeout=45000)
            elif phase == "add":
                view.node("board-empty")
                view.click("nav-reader", "article-title", TITLE)
                view.click("collect", "board-title", TITLE)
                saved = page.evaluate(INDEX, False)
                assert json.loads(saved) == {"version": 2, "entries": [{"kind": "article", "id": digest}]}
            elif phase == "update-failure":
                view.node("board-title", TITLE)
                assert page.evaluate(INDEX, False) == saved
                view.click("nav-reader", "article-title", TITLE)
                view.click("article-next", "article-title", "Bring your own reading list")
                fail_add(view)
                assert page.evaluate(INDEX, False) == saved
                assert not page.evaluate("boardProbe.removals")
            elif phase in ("external-add", "external-remove"):
                view.node("board-title", TITLE)
                assert record["before"] == saved
                if phase == "external-add":
                    view.click("nav-reader", "article-title", TITLE)
                    view.click("article-next", "article-title", "Bring your own reading list")
                page.evaluate(REPLACE, [])
                before = page.evaluate("({...boardProbe})")
                if phase == "external-add":
                    view.click("collect", "board-title", "Bring your own reading list")
                    current = json.loads(page.evaluate(INDEX, False))
                    second = ElementTree.parse(args.site / "welcome.xml").findall("./channel/item")[1]
                    second_export = second.findtext("title") + "\n\n" + second.findtext("description") + "\n"
                    second_digest = hashlib.sha256(second_export.encode()).hexdigest()
                    assert current == {"version": 2, "entries": [{"kind":"article", "id":second_digest}]}
                    assert page.evaluate("boardProbe.writes") == before["writes"] + 1
                    assert page.evaluate("boardProbe.removals") == before["removals"]
                else:
                    view.click("board-remove", "board-empty")
                    assert page.evaluate(INDEX, False) == "[]"
                    assert page.evaluate("boardProbe") == before
                page.evaluate(REPLACE, json.loads(saved))
            elif phase == "existing-empty":
                view.node("board-title", TITLE)
                assert record["before"] == saved
                view.click("board-read", "article-title", TITLE)
                # An empty entry appeared after restore, before this write.
                assert page.evaluate(INDEX, True) == ""
                before = page.evaluate("({...boardProbe})")
                view.click("collect", "board-unavailable")
                assert page.evaluate("boardProbe") == before
                assert page.evaluate(INDEX, False) == ""
                assert not page.evaluate("boardProbe.removals")
            else:
                view.node("board-unavailable")
                view.click("board-retry", "shell-status", "Board unavailable")
                view.click("nav-reader", "article-title", TITLE)
                view.click("collect", "board-unavailable")
                assert page.evaluate(INDEX, False) == ""
                assert page.evaluate("boardProbe") == {"writes": 0, "faults": 0, "removals": 0}
        finally:
            record.update(probe=page.evaluate("boardProbe"), after=page.evaluate(INDEX, False))
            page.screenshot(path=out / (phase + ".png"))
            (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
            page.close()
            context.close()


def identity_reopen(pw, args, origin, backend, profile):
    out = args.out / backend
    out.mkdir()
    report = {"backend": backend, "clicks": [], "checks": {}}
    digests = [hashlib.sha256(("Same title\n\n" + body + "\n").encode()).hexdigest() for body in ["Original body", "Replacement body"]]
    for reopen in [False, True]:
        context = pw.chromium.launch_persistent_context(profile, executable_path=args.executable, viewport={"width":1440,"height":1120})
        if backend == "IndexedDB": context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        context.add_init_script(PROBE)
        page = context.pages[0]
        try:
            page.goto(origin)
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            view = StaticCanvas(context, report)
            view.node("home")
            if not reopen:
                for body in ["Original body", "Replacement body"]:
                    view.click("nav-reader", "article-title")
                    view.click("reader-source-menu", "reader-open-feed")
                    rss = ('<rss version="2.0"><channel><title>Same title feed</title><item><title>Same title</title><description>' + body + '</description></item></channel></rss>').encode()
                    view.click("reader-open-feed", "reader-feed-status", "Local feed saved", files={"name":"same.xml","mimeType":"application/xml","buffer":rss})
                    view.click("reader-source-menu", "article-body", body)
                    view.click("collect", "board-title", "Same title")
                expected = {"version":2,"entries":[{"kind":"article","id":d} for d in reversed(digests)]}
                assert json.loads(page.evaluate(INDEX,False)) == expected
                report["checks"]["beforeRestart"] = expected
                page.wait_for_function("() => Boolean(navigator.serviceWorker.controller)", timeout=45000)
            else:
                view.node("board-title", "Same title")
                view.click("board-remove", "read-unavailable")
                expected = {"version":2,"entries":[{"kind":"article","id":digests[0]}]}
                assert json.loads(page.evaluate(INDEX,False)) == expected
                report["checks"]["afterRestartRemove"] = expected
            page.screenshot(path=out / ("reopened.png" if reopen else "collected.png"))
        finally:
            report["index"] = page.evaluate(INDEX,False)
            (out/"identity-report.json").write_text(json.dumps(report,indent=2)+"\n")
            page.close()
            context.close()


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--identity-only", action="store_true")
    parser.add_argument("--phases", help="Isolate named scenarios while preserving strict assertions")
    parser.add_argument("--existing-only", action="store_true", help="Run existing-document scenarios independently of missing-index rollback")
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"])
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    with sync_playwright() as pw, product.serve(args.site, []) as origin:
        for backend in ([args.storage] if args.storage else ["OPFS", "IndexedDB"]):
            with tempfile.TemporaryDirectory() as profile:
                (identity_reopen if args.identity_only else exercise)(pw, args, origin, backend, profile)
                print(backend, "verified", flush=True)
