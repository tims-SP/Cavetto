#!/usr/bin/env python3
"""FTR-ECO-003: replace the Web Board index under live Reader and Board modules.

Use debug feed-reader and staging-board bundles. Disposable frames transport
messages and button events. Shell navigation and inactive VM slots are stubbed.
"""
import argparse
import hashlib
import json
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
ORIGIN = "http://127.0.0.1/"
OPEN = """
async ({bundles, feed, backend}) => {
  const {foundation, openLibrary} = await import("/cavetto-foundation.js");
  const library = await openLibrary();
  if (library.backend !== backend) throw Error("Wrong backend");
  const key = "board.json";
  // IDB state has no mtime. For OPFS expose a single timestamp to the host
  // without changing the File's underlying bytes, size or read semantics.
  if (backend === "OPFS") {
    const get = FileSystemFileHandle.prototype.getFile;
    FileSystemFileHandle.prototype.getFile = async function() {
      const file = await get.call(this);
      if (this.name === key) Object.defineProperty(file, "lastModified", {value:1700000000000});
      return file;
    };
  }
  window.replaceIndex = value => library.store(key, value);
  window.disk = async () => {
    if (backend === "OPFS") {
      let dir = await navigator.storage.getDirectory();
      for (const part of ["cavetto-foundation", "sandboxes", "staging-board", "business"])
        dir = await dir.getDirectoryHandle(part);
      const file = await (await dir.getFileHandle(key)).getFile();
      return [await file.text(), file.size, file.lastModified];
    }
    const text = JSON.stringify(await library.read(key));
    return [text, new TextEncoder().encode(text).length, null];
  };
  window.source = async () => Array.from(new Uint8Array(await library.readHome("original.txt")));
  window.seed = bytes => library.writeHome("original.txt", new Uint8Array(bytes));

  function open(bundle, index) {
    let revision = 0, vm;
    const batches = [];
    function result(reply) {
      vm?.__cavettoTick();
      return {reply, batches:batches.splice(0), revision:++revision, nodes:1};
    }
    if (index !== 1 && index !== 2) {
      return {initial:result(), fitsMailbox:() => true, close() {}, dispatch({message}) {
        if (index === 0 && message?.type === "state") window.statusText = message.value.status;
        return result(JSON.stringify(index === 0 && message?.type === "drain" ? {action:"board"} : null));
      }};
    }
    const frame = document.createElement("iframe");
    document.body.append(frame);
    vm = frame.contentWindow;
    vm.cavettoEmit = raw => batches.push(JSON.parse(raw));
    const script = vm.document.createElement("script");
    script.textContent = bundle.source;
    vm.document.body.append(script);
    return {initial:result(), fitsMailbox:() => true, close:() => frame.remove(), async dispatch(input) {
      const message = input.message;
      if (message) {
        if (index === 2 && message.type === "state") window.boardIds = message.value.items.map(item => item.id);
        if (index === 2 && message.type === "board_document" && message.value.op === "change" && window.race) {
          // A second session commits after the host read, before publication.
          await replaceIndex(window.race);
          window.race = null;
        }
        return result(vm.__cavettoReceive(message));
      }
      for (const event of input) {
        if (!vm.__cavettoDispatchEvent({publicId:event.public_id, eventType:"click"})) throw Error(event.public_id);
      }
      return result();
    }};
  }
  const role = name => ({manifest:JSON.stringify({artifact_id:name + ":debug"}), source:""});
  window.start = async () => {
    const host = await foundation({...role("shell"), feed}, open, () => {}, () => {},
      {bundle:name => bundles[name] ?? role(name.split(".")[0])});
    let turn = host.initial;
    window.click = async (owner, id) => {
      turn = await host.dispatch([{scene_revision:turn.revision, target_node_id:owner * 2**32 + 1,
        phase:"target", event_type:"click", public_id:id}]);
    };
  };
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


def article(title):
    text = f"{title}\n\nBody\n"
    return dict(reader=dict(id=hashlib.sha256(text.encode()).hexdigest(), title=title, pages=["Body"]), text=text)


def document(*ids):
    return dict(version=2, entries=[dict(kind="article", id=item) for item in ids])


def exercise(browser, bundles, backend, case):
    context = browser.new_context()
    context.route("**/*", serve)
    if backend == "IndexedDB":
        context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
    page = context.new_page()
    page.goto(ORIGIN)
    feed = [article(title) for title in ("New", "Old", "Restored")]
    new, old, restored = [item["reader"]["id"] for item in feed]
    args = dict(bundles=bundles, feed=feed, backend=backend)
    run = page.evaluate
    run(OPEN, args)
    original = list(feed[1]["text"].encode())
    run("bytes => seed(bytes)", original)

    def check(*ids):
        text, size, stamp = run("disk()")
        assert text == json.dumps(document(*ids), separators=(",", ":")), (backend, case, text)
        assert run("source()") == original
        return size, stamp

    remove = case == "remove"
    prefix = [new] if remove else []
    run("value => replaceIndex(value)", document(*prefix, old))
    before = check(*prefix, old)
    run("start()")
    if remove:
        run("click(0, 'nav-board')")
        assert run("boardIds") == [new, old]
    replacement = document(*prefix, restored)
    if case == "race":
        run("value => { window.race = value; }", replacement)
    else:
        run("value => replaceIndex(value)", replacement)
        assert check(*prefix, restored) == before
    run("click(2, 'board-remove')" if remove else "click(1, 'collect')")
    expected = [restored] if remove or case == "race" else [new, restored]
    if case == "race":
        assert run("window.race === null") and "Board changed" in run("statusText")
    check(*expected)
    assert run("boardIds") == expected

    # Use the restored reference before reloading, then verify the persisted result.
    if case in ("collect-remove", "remove"):
        if not remove:
            run("click(2, 'board-next')")
        run("click(2, 'board-remove')")
        expected.remove(restored)
        check(*expected)
    page.reload()
    run(OPEN, args)
    run("start()")
    run("click(0, 'nav-board')")
    assert run("boardIds") == expected
    check(*expected)
    context.close()
    print(backend, case, "PASS", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--executable")
    args = parser.parse_args()
    bundles = {}
    for name in ("feed-reader.debug.js", "staging-board.debug.js"):
        source = (args.dist / name).read_text(encoding="utf-8")
        manifest = (args.dist / (name + ".manifest.json")).read_text(encoding="utf-8")
        assert hashlib.sha256(source.encode()).hexdigest() == json.loads(manifest)["artifact_digest"]
        bundles[name] = dict(source=source, manifest=manifest)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.executable)
        for backend in ("OPFS", "IndexedDB"):
            for case in ("collect", "race", "collect-remove", "remove"):
                exercise(browser, bundles, backend, case)
        browser.close()


if __name__ == "__main__":
    main()
