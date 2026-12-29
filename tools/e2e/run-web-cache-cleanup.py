#!/usr/bin/env python3
"""FTR-ECO-002: exercise the Files action with compiled Solid bundles and browser storage.

Run node tools/build.mjs --foundation --profile=release first. Disposable frames
stand in for the VM transport. This checks published state, not Rune hit testing.
"""

import argparse
from pathlib import Path
import sys

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from package_web import MODULES, WEB, read_asset

SCENARIO = r"""
async ({bundles, backend}) => {
  const {foundation, openLibrary} = await import("/cavetto-foundation.js");
  const check = (ok, why) => { if (!ok) throw Error(backend + ": " + why); };
  const library = await openLibrary();
  check(library.backend === backend, "wrong storage backend");
  const bytes = value => new TextEncoder().encode(value).buffer;
  await library.writeHome("Documents/keep.txt", bytes("unchanged"));
  const home = JSON.stringify((await library.stats()).cavetto_home);

  // Run the actual Shell, Home and Files handlers. Observe their state messages
  // and the text emitted by Shell rather than invoking storageCleanup directly.
  const states = [];
  function open(bundle, index) {
    const lifetime = new AbortController();
    const frame = document.createElement("iframe");
    document.body.append(frame);
    const vm = frame.contentWindow;
    const batches = [];
    vm.cavettoEmit = raw => batches.push(JSON.parse(raw));
    const script = vm.document.createElement("script");
    script.textContent = bundle.source;
    vm.document.body.append(script);
    let revision = 0;
    function result(reply) {
      vm.__cavettoTick();
      return {reply, batches:batches.splice(0), revision:++revision, nodes:1};
    }
    return {
      initial:result(), signal:lifetime.signal,
      close() { lifetime.abort(); frame.remove(); },
      dispatch(input) {
        if (input.message) {
          if (input.message.type === "state") states[index] = input.message.value;
          return result(vm.__cavettoReceive(input.message));
        }
        for (const event of input) {
          check(vm.__cavettoDispatchEvent({publicId:event.public_id, eventType:"click"}), event.public_id);
        }
        return result();
      },
    };
  }
  const host = await foundation({...bundles["shell.js"], feed:[]}, open, () => {}, () => {},
    {bundle:name => bundles[name]});
  let turn = host.initial;
  async function click(owner, id) {
    turn = await host.dispatch([{scene_revision:turn.revision, target_node_id:owner * 2**32 + 1,
      phase:"target", event_type:"click", public_id:id}]);
  }
  const clean = () => click(3, "storage-cleanup-caches");
  await click(4, "nav-files");
  await clean();
  check(states[0].status === "Cleaned 0 B caches · Home preserved", "missing prior success");
  const previous = states[3];

  const name = "cavetto-foundation";
  const files = [["system/cache/first", "abc"], ["sandboxes/images/cache/second", "12345"]];
  const opfs = backend === "OPFS";
  let restore;
  if (opfs) {
    const root = await (await navigator.storage.getDirectory()).getDirectoryHandle(name);
    let file;
    for (const [path, value] of files) {
      let dir = root;
      const parts = path.split("/");
      const leaf = parts.pop();
      for (const part of parts) dir = await dir.getDirectoryHandle(part, {create:true});
      file = await dir.getFileHandle(leaf, {create:true});
      const writer = await file.createWritable();
      await writer.write(bytes(value));
      await writer.close();
    }
    // The system cache is visited first. Hold the later app entry open.
    const lock = await file.createWritable();
    restore = () => lock.abort();
  } else {
    const db = await new Promise((resolve, reject) => {
      const request = indexedDB.open(name);
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    await new Promise((resolve, reject) => {
      const tx = db.transaction("state", "readwrite");
      for (const [key, value] of files) tx.objectStore("state").add(bytes(value), key);
      tx.oncomplete = resolve;
      tx.onabort = () => reject(tx.error);
    });
    db.close();
    // Abort the real transaction after its second deletion, rolling back both.
    const remove = IDBCursor.prototype.delete;
    IDBCursor.prototype.delete = function () {
      const request = remove.call(this);
      if (this.key === "system/cache/first") {
        const tx = this.source.transaction;
        request.addEventListener("success", () => tx.abort());
      }
      return request;
    };
    restore = () => { IDBCursor.prototype.delete = remove; };
  }
  let actual;
  try {
    await clean();
    actual = await library.stats(false);
  } finally {
    await restore();
  }
  const remaining = opfs ? 5 : 8;
  const status = states[0].status;
  check(states[3] !== previous && JSON.stringify(states[3].storage) === JSON.stringify(actual),
    "Files did not receive current usage");
  check(actual.system.cache_bytes === (opfs ? 0 : 3) &&
    actual.app_sandboxes.find(app => app.app === "images").cache_bytes === 5, "wrong remaining bytes");
  check(status.includes("Cache cleanup failed") && status.includes("Try again") &&
    !status.includes("Cleaned") && status.includes(opfs ? "Some caches" : "No caches"), status);
  check(turn.batches[0].surfaces[0].flat().some(op =>
    (op[0] === "text" && op[2] === status) || (op[0] === "create" && op[4] === status)),
    "failure not rendered by Shell");
  check(JSON.stringify((await library.stats()).cavetto_home) === home, "Home changed on failure");
  const failedState = states[3];
  await clean();
  check(states[3] !== failedState &&
    JSON.stringify(states[3].storage) === JSON.stringify(await library.stats(false)), "stale retry usage");
  check(states[0].status === "Cleaned " + remaining + " B caches · Home preserved", "retry receipt");
  const after = await library.stats();
  check(after.system.cache_bytes === 0 && after.app_sandboxes.every(app => !app.cache_bytes),
    "retry left caches");
  check(JSON.stringify(after.cavetto_home) === home, "Home changed on retry");
  host.close();
  library.close?.();
  return {backend, status, remaining, retry:states[0].status};
}
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--executable")
    args = parser.parse_args()
    apps = ("shell", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video")
    bundles = {app + ".js": {"source": (args.dist / (app + ".js")).read_text(encoding="utf-8"),
                            "manifest": (args.dist / (app + ".js.manifest.json")).read_text(encoding="utf-8")}
               for app in apps}
    origin = "http://127.0.0.1:18876/"
    modules = {origin + path.name: read_asset(path)
               for path in (WEB / f"cavetto-{name}.js" for name in MODULES)}

    def serve(route):
        if route.request.url == origin:
            route.fulfill(content_type="text/html", body="<!doctype html><body></body>")
        elif route.request.url in modules:
            route.fulfill(content_type="text/javascript", body=modules[route.request.url])
        else:
            route.abort()

    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.executable)
        for backend in ("OPFS", "IndexedDB"):
            context = browser.new_context()
            try:
                context.route("**/*", serve)
                if backend == "IndexedDB":
                    context.add_init_script("Object.defineProperty(navigator,'locks',{value:undefined})")
                page = context.new_page()
                page.goto(origin)
                print(page.evaluate(SCENARIO, {"bundles": bundles, "backend": backend}))
            finally:
                context.close()
        browser.close()


if __name__ == "__main__":
    main()
