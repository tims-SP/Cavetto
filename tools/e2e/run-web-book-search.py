#!/usr/bin/env python3
"""Check real browser storage and the bounded Books data bridge, not Rune GUI input."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
SCENARIO = r'''async () => {
  const {openLibrary, bookReadChunk, bookRenderedContext} = await import("/library.js");
  const {beginBookSearch, acceptBookChunk} = await import("/book-search.js");
  const require = (ok, message) => { if (!ok) throw Error(message); };
  const shared = await (await fetch("/book-context.json")).json();
  const sharedContext = await bookRenderedContext({...shared.projection, name:shared.name, revision:shared.expectedRawRevision});
  require(sharedContext === shared.expectedContext, "Web/Native parsed-context fixture disagrees");
  const id = "a".repeat(16), sourceRevision = "a".repeat(64);
  const library = await openLibrary("book-search-check");
  const passages = [...Array(17).fill("Never excerpted body text"),
    "x".repeat(4087) + "boundary emoji 🙂" + "a" + "\u0301".repeat(10000) + " final needle"];
  const imported = {id, name:"long.txt", title:"long.txt", author:"", chapters:[[0,"Section 1"]], revision:sourceRevision, passages};
  imported.context = await bookRenderedContext(imported);
  const revision = imported.context;
  await library.store("books.json", {shelf:[imported]});
  const record = (await library.read("books.json", null)).shelf[0];
  const query = "boundary emoji 🙂";
  let scan = beginBookSearch(id, revision, 1, query), turns = 0, bytes = 0;
  while (!scan.complete) {
    const part = bookReadChunk(record, id, revision, scan.next, scan.within);
    const message = {...part, id, revision, token:1, query:scan.query};
    const size = part.passages.reduce((sum, item) => sum + new TextEncoder().encode(item.text).length, 0);
    require(size <= 16384 && part.passages.length <= 16, "unbounded passage response");
    require(new TextEncoder().encode(JSON.stringify(message)).length <= 131072, "mailbox envelope too large");
    bytes += size;
    scan = acceptBookChunk(scan, message);
    require(scan && !scan.error, "valid fragment response was rejected");
    require(++turns < 100, "cursor did not advance");
  }
  require(JSON.stringify(scan.matches) === "[17]", "whole-book late/cross-fragment match was missed");
  require(bytes === passages.reduce((sum, text) => sum + new TextEncoder().encode(text).length, 0), "publication text was truncated");
  let denied = false;
  try { bookReadChunk(record, id, "b".repeat(64), 0); } catch { denied = true; }
  require(denied, "old source revision was read");
  const stale = beginBookSearch("b".repeat(16), "b".repeat(64), 2, "final needle");
  const old = {...bookReadChunk(record, id, revision, 0), id, revision, token:1, query:scan.query};
  require(acceptBookChunk(stale, old) === undefined, "late response polluted another book");
  const snapshot = await library.read("books.json", null);
  const annotation = {highlight:true, note:"Discuss the source 🙂"};
  const updated = {...snapshot, annotations:{[revision]:{"17":annotation}}};
  await library.compareAndStore("books.json", snapshot, updated, 64 * 1024 * 1024);
  const newer = {...updated, annotations:{[revision]:{"17":{highlight:true, note:"External newer note"}}}};
  await library.store("books.json", newer);
  let conflict = false;
  try { await library.compareAndStore("books.json", updated, snapshot, 64 * 1024 * 1024); } catch { conflict = true; }
  require(conflict, "stale Books page overwrote external annotations");
  require((await library.read("books.json", null)).annotations[revision]["17"].note === "External newer note", "external annotation was changed");
  library.close?.();
  const reopened = await openLibrary("book-search-check");
  require((await reopened.read("books.json", null)).shelf[0].passages[17] === passages[17], "search changed saved publication");
  require((await reopened.read("books.json", null)).annotations[revision]["17"].note === "External newer note", "annotation did not reopen");
  reopened.close?.();
  return {annotationRecovery:true, sharedContext, backend:library.backend, turns, bytes, matchedPassage:17, longPassageBytes:new TextEncoder().encode(passages[17]).length};
}'''

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--executable", default="/usr/bin/chromium")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    model = args.out / "book-search.js"
    subprocess.run(["node", "--input-type=module", "-e",
        'import {build} from "esbuild"; await build({entryPoints:[process.argv[1]],outfile:process.argv[2],bundle:true,format:"esm",platform:"browser"});',
        str(ROOT / "apps/foundation/book-search.ts"), str(model)], cwd=ROOT, check=True)
    adapter = ROOT / "platforms/web/cavetto-foundation.js"
    files = {"library.js":adapter.read_bytes(), "book-search.js":model.read_bytes(),
        "book-context.json":(ROOT / "tests/fixtures/book-context.json").read_bytes()}
    for name in ("cavetto-video.js", "cavetto-video-static.js",
                 "cavetto-builtin-access.js", "cavetto-board-item-intake.js"):
        files[name] = adapter.with_name(name).read_bytes()
    report = {"adapter_sha256":hashlib.sha256(files["library.js"]).hexdigest(),
        "model_sha256":hashlib.sha256(files["book-search.js"]).hexdigest(), "cases":[]}
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.executable)
        report["browser"] = browser.version
        for fallback in (False, True):
            context = browser.new_context()
            def serve(route):
                name = route.request.url.rsplit("/", 1)[-1]
                route.fulfill(content_type="text/javascript" if name in files else "text/html",
                    body=files.get(name, b"<!doctype html><title>Books data bridge</title>"))
            context.route("**/*", serve)
            page = context.new_page()
            if fallback:
                page.add_init_script("Object.defineProperty(navigator,'locks',{value:undefined});")
            page.goto("http://127.0.0.1:18876/")
            case = page.evaluate(SCENARIO)
            expected = "IndexedDB" if fallback else "OPFS"
            if case["backend"] != expected:
                raise AssertionError(f"Expected {expected}, exercised {case['backend']}")
            report["cases"].append(case)
            context.close()
        browser.close()
    (args.out / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print("PASS browser Books bridge: OPFS/IndexedDB, full text, long Unicode passage and stale source isolation")

if __name__ == "__main__":
    main()
