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
    return Array.isArray(value) ? JSON.stringify(value) : value;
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
    page.locator("#notice span", has_text="The action could not finish").wait_for()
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
    for phase in ("first-failure", "add", "update-failure", "external-add", "external-remove", "existing-empty", "retry-empty"):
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
                assert json.loads(saved) == [digest]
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
                view.click("collect" if phase == "external-add" else "board-remove", "board-unavailable")
                assert page.evaluate(INDEX, False) == "[]"
                assert page.evaluate("boardProbe") == before
                view.click("board-retry", "board-empty")
                page.evaluate(REPLACE, [digest])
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


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"])
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    with sync_playwright() as pw, product.serve(args.site, []) as origin:
        for backend in ([args.storage] if args.storage else ["OPFS", "IndexedDB"]):
            with tempfile.TemporaryDirectory() as profile:
                exercise(pw, args, origin, backend, profile)
                print(backend, "verified", flush=True)
