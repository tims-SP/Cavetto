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
async ({bundle, backend, deny}) => {
  const {foundation, openLibrary} = await import("/cavetto-foundation.js");
  const lib = window.lib = await openLibrary();
  if (lib.backend !== backend) throw Error("Wrong storage backend");
  if (!deny) await lib.writeHome("Pages.txt", new TextEncoder().encode("North\nSouth\n"));

  const audit = window.audit = {denied:[], writes:[]};
  function watch(proto, method, key, write) {
    const original = proto[method];
    proto[method] = function(...args) {
      const name = String(key(this, args)).split("/").pop();
      if (write && /^(books.*\.json|excerpt-.*\.md)$/.test(name)) audit.writes.push(name);
      if (!write && deny && name.endsWith(deny)) {
        audit.denied.push(name);
        throw new DOMException("Read denied", "NotAllowedError");
      }
      return original.apply(this, args);
    };
  }
  if (backend === "OPFS") {
    watch(FileSystemFileHandle.prototype, "getFile", file => file.name, false);
    watch(FileSystemFileHandle.prototype, "createWritable", file => file.name, true);
    watch(FileSystemDirectoryHandle.prototype, "removeEntry", (_, args) => args[0], true);
  } else {
    for (const method of ["get", "put", "add", "delete"]) {
      const slot = method === "put" || method === "add" ? 1 : 0;
      watch(IDBObjectStore.prototype, method, (_, args) => args[slot], method !== "get");
    }
  }

  function open(artifact, index) {
    let revision = 0;
    const batches = [];
    function result(reply) {
      vm?.__cavettoTick();
      return {reply, batches:batches.splice(0), revision:++revision, nodes:1};
    }
    let vm;
    if (index !== 6) {
      return {initial:result(), fitsMailbox:() => true, close() {}, dispatch(input) {
        return result(JSON.stringify(index === 0 && input.message?.type === "drain" ? {action:"books"} : null));
      }};
    }
    const frame = document.createElement("iframe");
    document.body.append(frame);
    vm = frame.contentWindow;
    vm.cavettoEmit = raw => batches.push(JSON.parse(raw));
    const script = vm.document.createElement("script");
    script.textContent = artifact.source;
    vm.document.body.append(script);
    return {initial:result(), fitsMailbox:() => true, close:() => frame.remove(), dispatch(input) {
      if (input.message) {
        if (input.message.type === "state") window.booksState = input.message.value;
        return result(vm.__cavettoReceive(input.message));
      }
      for (const event of input) {
        if (!vm.__cavettoDispatchEvent({publicId:event.public_id, eventType:"click"})) throw Error(event.public_id);
      }
      return result();
    }};
  }
  const role = name => ({manifest:JSON.stringify({artifact_id:name + ":debug"}), source:""});
  const host = await foundation({...role("shell"), feed:[]}, open, () => {}, () => {},
    {bundle:name => name === "books.debug.js" ? bundle : role(name.split(".")[0])});
  let turn = host.initial;
  window.click = async (id, owner = 6) => {
    turn = await host.dispatch([{scene_revision:turn.revision, target_node_id:owner * 2**32 + 1,
      phase:"target", event_type:"click", public_id:id}]);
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


def exercise(browser, bundle, backend):
    context = browser.new_context()
    context.route("**/*", serve)
    if backend == "IndexedDB":
        context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
    page = context.new_page()
    page.goto(ORIGIN)
    args = dict(bundle=bundle, backend=backend)
    page.evaluate(OPEN, args)
    for action in ("book-import", "book-excerpt", "book-export"):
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
    context.close()
    print(backend, "PASS denied Markdown, denied private index")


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
            exercise(browser, bundle, backend)
        browser.close()


if __name__ == "__main__":
    main()
