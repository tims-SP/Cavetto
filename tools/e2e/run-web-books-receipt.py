#!/usr/bin/env python3
"""FTR-ECO-002: reopen Books with a real debug bundle and disposable Web storage.

The frame runs Books handlers. Only navigation and inactive VM slots are stubbed.
This checks published state, not Rune hit testing or Worker mailbox limits.
"""
import argparse
import hashlib
import json
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
ORIGIN = "http://127.0.0.1/"
OPEN = r"""
async ({bundle, backend, deny, importFormats, withEpubParser, filesBundle, initialAnnotation, withConsent}) => {
  const {foundation, openLibrary, bookRenderedContext} = await import("/cavetto-foundation.js");
  const lib = window.lib = await openLibrary();
  if (lib.backend !== backend) throw Error("Wrong storage backend");
  const bytes = new TextEncoder();
  if (importFormats) {
    for (const [path, text] of Object.entries(importFormats)) await lib.writeHome(path, bytes.encode(text));
    const original = {id:"a".repeat(16), revision:"a".repeat(64),
      name:"Imports/Already Shelved.epub", title:"Previously saved book", author:"",
      passages:["An earlier passage", "The existing passage"], chapters:[[0,"The chapter"]]};
    original.context = await bookRenderedContext(original);
    await lib.store("books.json", {shelf:[original], current:original.id, positions:{[original.id]:1},
      bookmarks:{}, annotations:initialAnnotation ? {[original.context]:{1:initialAnnotation}} : {},
      excerpts:[], status:"", receipt:null});
  } else if (deny === undefined) await lib.writeHome("Pages.txt", bytes.encode("North\nSouth\n"));

  const audit = window.audit = {denied:[], writes:[], homeReads:[], bookExports:[], epubWrites:[]};
  function watch(proto, method, key, write, homeRead) {
    const original = proto[method];
    proto[method] = function(...args) {
      const path = String(key(this, args));
      const name = path.split("/").pop();
      if (homeRead?.(this)) audit.homeReads.push(path);
      if (write && /\.epub$/i.test(name)) audit.epubWrites.push(path);
      if (write && /^(books.*\.json|excerpt-.*\.md)$/.test(name)) audit.writes.push(name);
      if ((write && window.failIndex && name === "books.json") || (!write && deny && name.endsWith(deny))) {
        audit.denied.push(name);
        throw new DOMException("Access denied", "NotAllowedError");
      }
      return original.apply(this, args);
    };
  }
  if (backend === "OPFS") {
    watch(FileSystemFileHandle.prototype, "getFile", file => file.name, false, () => true);
    watch(FileSystemFileHandle.prototype, "createWritable", file => file.name, true);
    watch(FileSystemDirectoryHandle.prototype, "removeEntry", (_, args) => args[0], true);
  } else {
    for (const method of ["get", "put", "add", "delete"]) {
      const slot = method === "put" || method === "add" ? 1 : 0;
      watch(IDBObjectStore.prototype, method, (_, args) => args[slot], method !== "get",
        table => method === "get" && table.name === "files");
    }
  }

  let destination = "books";
  const booksLifetime = new AbortController();
  window.retireBooks = () => booksLifetime.abort();
  function open(artifact, index) {
    let revision = 0;
    const batches = [];
    function result(reply) {
      vm?.__cavettoTick();
      return {reply, batches:batches.splice(0), revision:++revision, nodes:1};
    }
    let vm;
    if (index !== 6 && !(index === 3 && filesBundle)) {
      return {initial:result(), fitsMailbox:() => true, close() {}, dispatch(input) {
        return result(JSON.stringify(index === 0 && input.message?.type === "drain" ? {action:destination} : null));
      }};
    }
    const frame = document.createElement("iframe");
    document.body.append(frame);
    vm = frame.contentWindow;
    window.labels = [];
    vm.cavettoEmit = raw => {
      const batch = JSON.parse(raw);
      if (index === 6) for (const op of batch) if (op[0] === "create" && typeof op[4] === "string") labels.push(op[4]);
      batches.push(batch);
    };
    const script = vm.document.createElement("script");
    script.textContent = artifact.source;
    vm.document.body.append(script);
    return {initial:result(), signal:booksLifetime.signal, fitsMailbox:() => true, close:() => frame.remove(), dispatch(input) {
      if (input.message) {
        if (input.message.type === "state") window[index === 6 ? "booksState" : "filesState"] = input.message.value;
        if (input.message.type === "drain" && window.pendingImport) {
          const path = window.pendingImport;
          window.pendingImport = null;
          return result(JSON.stringify({action:"books_import", path}));
        }
        const reply = vm.__cavettoReceive(input.message);
        if (input.message.type === "book_export_excerpt") {
          audit.bookExports.push({snapshot:input.message.value, text:JSON.parse(reply)});
        }
        return result(reply);
      }
      for (const event of input) {
        if (window.pendingImport) continue; // A direct request bypasses only the compiled button.
        if (!vm.__cavettoDispatchEvent({publicId:event.public_id, eventType:"click"})) throw Error(event.public_id);
      }
      return result();
    }};
  }
  const suffix = withConsent ? ".js" : ".debug.js";
  const profile = withConsent ? "release" : "debug";
  const role = name => ({manifest:JSON.stringify({artifact_id:name + ":" + profile}), source:""});
  const localFiles = filesBundle && await import("/cavetto-local-file.js");
  localFiles?.trackFileGestures();
  let inputTurn = Promise.resolve();
  const wake = () => {
    if (!filesBundle) return;
    inputTurn = inputTurn.then(async () => { turn = await host.poll() ?? turn; });
  };
  const bundles = {["books" + suffix]:bundle, ["file-manager" + suffix]:filesBundle};
  const host = await foundation({...role("shell"), feed:[]}, open, wake, () => {},
    {bundle:name => bundles[name] ?? role(name.split(".")[0]),
      ...(withConsent ? {open:() => {}, bindHomeFileRead:window.bindHomeFileRead} : {}),
      ...(withEpubParser ? {parseLocalEpub:window.fixtureEpubParser} : {})}, localFiles);
  let turn = host.initial;
  window.click = (id, owner = 6, claimGesture = false) => {
    const events = [{scene_revision:turn.revision, target_node_id:owner * 2**32 + 1,
      phase:"target", event_type:"click", public_id:id}];
    const gesture = claimGesture ? localFiles.fileGesture(events) : undefined;
    inputTurn = host.dispatch(events, gesture).then(next => { turn = next; });
    return inputTurn;
  };
  window.navigate = name => { destination = name; return click("nav-" + name, 0); };
  window.requestImport = async path => {
    window.pendingImport = path;
    await click("book-import");
    return booksState;
  };
  await click("nav-books", 0);
  return window.booksState;
}
"""


def serve(route):
    url = route.request.url
    if url == ORIGIN:
        route.fulfill(content_type="text/html", body="<!doctype html><body></body>")
    elif url.startswith(ORIGIN + "cavetto-") and url.endswith(".js") and "/" not in url[len(ORIGIN):]:
        route.fulfill(content_type="text/javascript", path=ROOT / "platforms/web" / url[len(ORIGIN):])
    else:
        route.abort()


# Mutate only the synthetic export in this disposable origin.
REMOVE = """
async file => {
  if (lib.backend === "OPFS") {
    let dir = await navigator.storage.getDirectory();
    const parts = file.split("/");
    for (const part of ["cavetto-foundation", "home", ...parts.slice(0, -1)]) {
      dir = await dir.getDirectoryHandle(part);
    }
    await dir.removeEntry(parts.at(-1));
  } else {
    await new Promise((resolve, reject) => {
      const request = indexedDB.open("cavetto-foundation");
      request.onerror = () => reject(request.error);
      request.onsuccess = () => {
        const db = request.result;
        const tx = db.transaction("files", "readwrite");
        tx.objectStore("files").delete(file);
        tx.oncomplete = () => { db.close(); resolve(); };
        tx.onabort = () => { db.close(); reject(tx.error); };
      };
    });
  }
}
"""


def check_recovery(page, args):
    def indexes():
        return page.evaluate("Promise.all([lib.read('books.json'), lib.read('books.previous.json')])")

    def read(path):
        return bytes(page.evaluate("async file => Array.from(new Uint8Array(await lib.readHome(file)))", path))

    before = indexes()
    prior = before[0]["receipt"]["file"]
    first = read(prior)
    assert b"North" in first
    # Reopening selects the latest excerpt (South). Next would wrap back to North.
    page.evaluate("window.failIndex = true")
    page.evaluate("click('book-export')")
    saved = page.evaluate("booksState")
    receipt = saved["receipt"]
    path = receipt["file"]
    original = read(path)
    assert path != prior and b"South" in original
    assert receipt["status"] == "saved" and "Could not update" in saved["status"]
    assert hashlib.sha256(original).hexdigest() == receipt["sha256"] and len(original) == receipt["bytes"]
    assert page.evaluate("audit.denied") == ["books.json"] and indexes() == before
    proof = page.evaluate("lib.read('books.export.json')")
    assert proof and proof["file"] == path

    for variant in ("intact", "index-denied", "proof-denied", "file-denied", "changed", "missing"):
        if variant in ("changed", "missing"):
            page.evaluate(REMOVE, path)
        if variant == "changed":
            changed = bytes([original[0] ^ 1]) + original[1:]
            page.evaluate("([file, data]) => lib.writeHome(file, new Uint8Array(data))", [path, list(changed)])
        deny = {"index-denied": "books.json", "proof-denied": "books.export.json", "file-denied": path.split("/")[-1]}.get(variant, "")
        page.reload()
        state = page.evaluate(OPEN, dict(args, deny=deny))
        labels = page.evaluate("labels")
        audit = page.evaluate("audit")
        assert not audit["writes"] and bool(audit["denied"]) == bool(deny), audit
        if variant == "index-denied":
            assert not state["shelf"] and not state["current"] and not state.get("excerpts")
            assert not state.get("receipt") and not any(path in text or prior in text for text in labels)
            continue
        assert indexes() == before and read(prior) == first
        assert state["current"] == saved["current"] and state["excerpts"] == saved["excerpts"]
        assert not any("Saved to " in label or prior in label for label in labels), labels
        if variant == "intact":
            assert state["receipt"] == dict(receipt, status="recovered", warning="index_update_failed")
            assert "Content verified. Original export unconfirmed." in labels
            assert f"{path} · {len(original)} B" in labels
        else:
            assert state["receipt"] == {"status": "unknown"} and state["status"] == "Export unconfirmed."
            assert "Check Files before exporting again." in labels
            assert not any(path in label for label in labels)
        if variant != "proof-denied":
            assert page.evaluate("lib.read('books.export.json')") == proof
        if variant == "missing":
            assert not page.evaluate("file => lib.scanHome(['md'], 65536).then(files => files.includes(file))", path)
        elif variant != "file-denied":
            assert read(path) == (changed if variant == "changed" else original)


def exercise(browser, bundle, backend):
    context = browser.new_context()
    context.route("**/*", serve)
    if backend == "IndexedDB":
        context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
    page = context.new_page()
    page.goto(ORIGIN)
    args = dict(bundle=bundle, backend=backend)
    page.evaluate(OPEN, args)
    for action in ("book-import", "book-excerpt", "book-page-next", "book-excerpt",
                   "book-excerpt-prev", "book-export"):
        page.evaluate("id => click(id)", action)
    saved = page.evaluate("booksState")
    assert saved["receipt"]["status"] == "saved"
    index = page.evaluate("lib.read('books.json')")
    assert index["receipt"] == saved["receipt"]
    for deny in (".md", "books.json"):
        page.reload()
        state = page.evaluate(OPEN, dict(args, deny=deny))
        audit = page.evaluate("audit")
        assert audit["denied"] and not audit["writes"], audit
        if deny == ".md":
            assert state["receipt"] == {"status": "unknown"}
            assert state["status"] == "Export unconfirmed."
            assert not state["available"]
            for key in ("shelf", "current", "excerpts"):
                assert state[key] and state[key] == saved[key]
            assert page.evaluate("lib.read('books.json')") == index
        else:
            assert not state["shelf"] and not state["current"]
            assert not state.get("excerpts") and not state.get("receipt")
    page.reload()
    page.evaluate(OPEN, dict(args, deny=""))
    check_recovery(page, args)
    context.close()
    print(backend, "PASS denied Markdown, denied private index, failed index commit and read-only recovery")


def exercise_import_formats(browser, bundle, backend):
    epub = "Imports/Unread.EPUB"
    original = "Imports/Already Shelved.epub"
    marker = "Unsupported synthetic bytes"
    supported = {"Imports/Plain.txt": "Plain paragraph", "Imports/Markup.md": "# Markdown heading",
                 "Imports/Page.htm": "<p>HTML paragraph</p>"}
    with browser.new_context() as context:
        context.route("**/*", serve)
        if backend == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page = context.new_page()
        page.goto(ORIGIN)
        state = page.evaluate(OPEN, dict(bundle=bundle, backend=backend,
                                          importFormats={epub: marker, original: marker, **supported}))
        assert set(state["available"]) == {epub, original, *supported}, state
        assert state["current"]["text"] == "The existing passage" and state["current"]["position"] == 1
        opened = page.evaluate("audit.homeReads.splice(0)")
        index = page.evaluate("lib.read('books.json')")
        rejected = page.evaluate("requestImport", epub)
        direct = page.evaluate("audit.homeReads.splice(0)")
        assert rejected["status"] == "EPUB import is unavailable in this browser", rejected
        assert rejected["shelf"] == state["shelf"] and rejected["current"] == state["current"]
        assert page.evaluate("lib.read('books.json')") == index and page.evaluate("audit.writes") == []
        expected = ["Plain paragraph", "Markdown heading", "HTML paragraph"]
        for (path, _), text in zip(supported.items(), expected):
            imported = page.evaluate("requestImport", path)
            assert imported["status"] == "Book imported" and imported["current"]["text"] == text, imported
            assert imported["shelf"][0] == state["shelf"][0]
        imports = page.evaluate("audit.homeReads.splice(0)")
        # Check the very same key through readHome so a disconnected counter cannot pass.
        assert page.evaluate("async path => new TextDecoder().decode(await lib.readHome(path))", epub) == marker
        positive = page.evaluate("audit.homeReads")
        assert sum(Path(path).name == Path(epub).name for path in positive) == 1, positive
        counts = {step: [path for path in reads if path.lower().endswith(".epub")]
                  for step, reads in (("open", opened), ("direct", direct), ("supported", imports))}
        assert all(not hits for hits in counts.values()), (backend, counts)
    print(backend, "PASS zero EPUB reads during Books open, refused request and TXT/Markdown/HTML imports")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--executable")
    args = parser.parse_args()
    bundle = dict(source=(args.dist / "books.debug.js").read_text(encoding="utf-8"),
                  manifest=(args.dist / "books.debug.js.manifest.json").read_text(encoding="utf-8"))
    assert hashlib.sha256(bundle["source"].encode()).hexdigest() == json.loads(bundle["manifest"])["artifact_digest"]
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.executable)
        for backend in ("OPFS", "IndexedDB"):
            exercise_import_formats(browser, bundle, backend)
            exercise(browser, bundle, backend)
        browser.close()


if __name__ == "__main__":
    main()
