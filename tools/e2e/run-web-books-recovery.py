#!/usr/bin/env python3
"""Check a damaged Books index and user-directed recovery in a disposable static site."""
import argparse
import json
from pathlib import Path
import runpy
import shutil

from playwright.sync_api import sync_playwright

product = runpy.run_path(str(Path(__file__).with_name("run-web-product.py")))

# Change only the copy in this disposable origin. The good bytes and index
# must come from the actual file chooser, page change and bookmark action.
INDEX = """async operation => {
  const {openLibrary} = await import("/cavetto-foundation.js");
  const library = await openLibrary();
  try {
    const key = operation === "archive" ? "books.damaged.json" : "books.json";
    const index = await library.read(key, null);
    if (operation === "corrupt-copy") {
      const copy = await library.read("books.previous.json", null);
      copy.index.positions[index.current] = 0;
      await library.store("books.previous.json", copy);
    }
    if (operation === "no-copy") await library.store("books.previous.json", null);
    if (operation === "aggregate") {
      // Each field fits individually. The full UTF-8 projection exceeds 8 MiB.
      index.shelf[0].author = "";
      index.excerpts = Array.from({length:500}, (_, i) => ({
        title:"書".repeat(3000), chapter:"章".repeat(3000), text:"Passage",
        passage:i + 1, revision:index.shelf[0].revision,
      }));
    }
    if (operation === "damage" || operation === "aggregate") {
      if (operation === "damage") index.shelf[0].author = "A".repeat(4 * 1024 * 1024);
      await library.store("books.json", index);
    }
    const bytes = new TextEncoder().encode(JSON.stringify(index));
    const digest = await crypto.subtle.digest("SHA-256", bytes);
    return {backend:library.backend, bytes:bytes.length, digest:Array.from(new Uint8Array(digest),
      n => n.toString(16).padStart(2, "0")).join("")};
  } finally { library.close?.(); }
}"""


# Fail only the requested private write, in this disposable page.
BLOCK_WRITE = """target => {
  let blocked = 0;
  const deny = name => {
    if (target === "archive" ? name.startsWith("books.damaged") : name === "books.json") {
      blocked++;
      throw new DOMException("Books recovery test", "QuotaExceededError");
    }
  };
  if (navigator.storage.getDirectory) {
    const proto = FileSystemFileHandle.prototype;
    const create = proto.createWritable;
    proto.createWritable = function(...args) {
      deny(this.name);
      return create.apply(this, args);
    };
    window.resumeBooksWrites = () => { proto.createWritable = create; return blocked; };
  } else {
    const proto = IDBObjectStore.prototype;
    const op = target === "archive" ? "add" : "put";
    const write = proto[op];
    proto[op] = function(value, key) {
      if (this.name === "state" && String(key).startsWith("sandboxes/books/business/")) {
        deny(key.split("/").pop());
      }
      return write.apply(this, arguments);
    };
    window.resumeBooksWrites = () => { proto[op] = write; return blocked; };
  }
}"""

ARCHIVES = """async () => {
  const prefix = "sandboxes/books/business/";
  if (navigator.storage.getDirectory) {
    let dir = await navigator.storage.getDirectory();
    for (const part of ["cavetto-foundation", "sandboxes", "books", "business"]) {
      dir = await dir.getDirectoryHandle(part);
    }
    const names = [];
    for await (const name of dir.keys()) if (name.startsWith("books.damaged")) names.push(name);
    return names;
  }
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("cavetto-foundation");
    request.onerror = () => reject(request.error);
    request.onsuccess = () => {
      const db = request.result;
      const keys = db.transaction("state").objectStore("state").getAllKeys(
        IDBKeyRange.bound(prefix + "books.damaged", prefix + "books.damaged~"));
      keys.onerror = () => reject(keys.error);
      keys.onsuccess = () => resolve(keys.result.map(k => k.slice(prefix.length)));
      db.close();
    };
  });
}"""


def exercise(browser, site, storage, out):
    requests = []
    record = {"browser": browser.version, "storage": storage, "steps": [], "errors": []}
    out.mkdir(parents=True, exist_ok=False)
    page = browser.new_page(viewport={"width": 1170, "height": 960})
    if storage == "IndexedDB":
        page.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
    page.on("pageerror", lambda err: record["errors"].append(str(err)))
    snapshot = None

    def workers():
        return [w for w in page.workers if w.url.endswith("/cavetto-spidermonkey-worker.js")]

    def ready():
        nonlocal snapshot
        page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
        assert page.is_hidden("#startup"), page.inner_text("#status")
        snapshot = page.evaluate_handle(
            "async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
        node("home")
        assert len(workers()) == 8

    def node(key, text="", after=0):
        result = page.wait_for_function(product["LOOKUP"], timeout=9000,
                                        arg=dict(snapshot=snapshot, id=key, text=text, after=after))
        try:
            return result.json_value()
        finally:
            result.dispose()

    def click(key, dest, text="", file=None):
        start = node(key)
        box = start["bounds"]
        point = [box["x"] + box["width"] / 2, box["y"] + box["height"] / 2]
        assert page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", point)
        if file:
            with page.expect_file_chooser() as chooser:
                page.mouse.click(*point)
            chooser.value.set_files(file)
        else:
            page.mouse.click(*point)
        target = node(dest, text, start["revision"])
        assert target["frame"] > start["frame"]
        record["steps"].append(dict(click=key, bounds=box, target=dest, result=target, workers=len(workers())))
        return target["name"]

    def index(operation):
        return page.evaluate(INDEX, operation)

    def no_copy():
        click("nav-books", "book-recovery-status", "No verified copy")
        for key in ("book-restore", "book-import"):
            assert not page.evaluate(product["LOOKUP"], dict(snapshot=snapshot, id=key, text="", after=0))
        assert index("inspect") == record["damaged"]

    with product["serve"](site, requests) as origin:
        try:
            page.goto(origin)
            ready()
            click("nav-files", "files-import")
            click("files-import", "files-import-status", "Imported",
                  dict(name="Pages.txt", mimeType="text/plain", buffer=b"First page\nSecond page"))
            click("nav-books", "book-candidate", "Pages.txt")
            click("book-import", "book-passage", "First page")
            click("book-page-next", "book-passage", "Second page")
            click("book-bookmark", "book-bookmark", "Remove bookmark")
            record["good"] = index("inspect")
            assert record["good"]["backend"] == storage
            record["damaged"] = index("damage")
            page.evaluate("async () => !!await navigator.serviceWorker.ready")
            page.reload()
            ready()
            current = workers()
            click("nav-reader", "article-title", "Save a story")
            title = click("article-next", "article-title", "Bring your own")
            size = click("article-larger", "article-size", "20 px")
            page.screenshot(path=out / "reader-before.png")
            click("nav-books", "book-recovery-status", "last verified copy")
            node("book-restore", "Restore previous version")
            assert index("inspect") == record["damaged"]
            page.screenshot(path=out / "damaged.png")
            # A repaired index can exceed the mailbox while an earlier offer
            # is still visible. Neither archiving nor restoring is appropriate.
            record["oversized"] = index("aggregate")
            assert record["oversized"]["bytes"] > 8 * 1024 * 1024
            click("book-restore", "book-recovery-status", "Could not restore Books")
            assert index("inspect") == record["oversized"]
            assert page.evaluate(ARCHIVES) == []
            # Keep the large archive and retry checks on a genuinely invalid index.
            record["aggregate"] = index("damage")
            assert record["aggregate"]["bytes"] > record["oversized"]["bytes"]
            click("nav-books", "book-recovery-status", "last verified copy")
            node("nav-books", "Retry Books")
            assert index("inspect") == record["aggregate"]
            for target in ("archive", "archive", "main", "main"):
                page.evaluate(BLOCK_WRITE, target)
                try:
                    click("book-restore", "book-recovery-status", "Could not restore Books")
                finally:
                    blocked = page.evaluate("() => window.resumeBooksWrites()")
                assert blocked == 1, (target, blocked)
                assert index("inspect") == record["aggregate"]
                expected = [] if target == "archive" else ["books.damaged.json"]
                assert page.evaluate(ARCHIVES) == expected
                if expected:
                    assert index("archive") == record["aggregate"]
                click("nav-books", "book-recovery-status", "last verified copy")
            click("book-restore", "book-passage", "Second page")
            node("book-chapter", "2 / 2")
            assert index("archive") == record["aggregate"]
            node("book-bookmark", "Remove bookmark")
            assert index("inspect") == record["good"]
            assert page.evaluate(ARCHIVES) == ["books.damaged.json"]
            assert click("book-bookmark", "book-bookmark", "Bookmark") == "Bookmark"
            record["edited"] = index("inspect")
            assert record["edited"] != record["good"]
            page.screenshot(path=out / "recovered.png")
            assert click("nav-reader", "article-title", "Bring your own") == title
            assert node("article-size")["name"] == size
            page.screenshot(path=out / "reader-after.png")
            assert set(workers()) == set(current)
            page.reload()
            ready()
            click("nav-books", "book-passage", "Second page")
            assert node("book-bookmark", "Bookmark")["name"] == "Bookmark"
            assert index("inspect") == record["edited"]
            assert index("archive") == record["aggregate"]
            click("book-bookmark", "book-bookmark", "Remove bookmark")
            assert index("inspect") == record["good"]

            # A plausible but altered checkpoint and a missing copy both fail closed.
            assert index("damage") == record["damaged"]
            index("corrupt-copy")
            page.reload()
            ready()
            click("nav-reader", "article-title", "Save a story")
            no_copy()
            index("no-copy")
            no_copy()
            click("nav-reader", "article-title", "Save a story")
            assert not page.is_visible("#notice")
            assert not record["errors"] and not any(r.startswith("/bridge/") for r in requests)
            record["passed"] = True
        finally:
            record["finalWorkers"] = len(workers())
            if not record.get("passed"):
                page.screenshot(path=out / "failure.png")
            (out / "report.json").write_text(json.dumps(record, indent=2))
            page.context.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"])
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.executable)
        for backend in ([args.storage] if args.storage else ["OPFS", "IndexedDB"]):
            exercise(browser, args.site.resolve(), backend, args.out / backend)
            print(backend, "passed")
        browser.close()
