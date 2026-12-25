#!/usr/bin/env python3
"""Exercise the actual browser library in isolated, disposable origins.

This adapter check needs Playwright and a browser. The separate Foundation CLI
scenario covers Worker/Rune interaction and file recovery through the bridge.
"""
import argparse
import hashlib
import json
from pathlib import Path
import sys

from playwright.sync_api import sync_playwright

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from package_web import MODULES, WEB, read_asset

SCENARIO = r"""
async () => {
  const { openLibrary } = await import("/library.js");
  const require = (value, message) => { if (!value) throw Error(message); };
  const rejects = async (fn, label) => {
    try { await fn(); } catch { return; }
    throw Error("Unexpected success: " + label);
  };
  const name = "cavetto-foundation-isolated-test";
  const id = "isolated-test";
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  const bytes = value => encoder.encode(value).buffer;
  const library = await openLibrary(id);
  const opfs = library.backend === "OPFS";
  const root = opfs && await (await navigator.storage.getDirectory()).getDirectoryHandle(name);
  const db = !opfs && await new Promise((resolve, reject) => {
    const request = indexedDB.open(name);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  async function seed(path, value) {
    if (opfs) {
      let dir = root;
      const parts = path.split("/");
      for (const part of parts.slice(0, -1)) dir = await dir.getDirectoryHandle(part, { create:true });
      const dest = await dir.getFileHandle(parts.at(-1), { create:true });
      const stream = await dest.createWritable();
      await stream.write(bytes(value));
      await stream.close();
    } else {
      await new Promise((resolve, reject) => {
        const tx = db.transaction("state", "readwrite");
        tx.objectStore("state").add(bytes(value), path);
        tx.oncomplete = resolve;
        tx.onabort = () => reject(tx.error);
      });
    }
  }
  await library.store("board.json", ["one"]);
  await library.store("books.json", { page:7 });
  await library.writeHome("Documents/main.txt", bytes("my document"));
  await library.writeHome("Documents/images/photo.png", bytes("file bytes"));
  await rejects(() => library.writeHome("Documents/main.txt", bytes("replace")), "overwrite");
  for (const path of ["", "/etc", "../escape", "Documents//x", "x\\y", "foo/.hidden"]) {
    await rejects(() => library.writeHome(path, bytes("x")), "unsafe path " + path);
  }
  await rejects(() => library.store("__proto__", 3), "unknown state");
  await rejects(() => library.readHome("Documents/main.txt", 3), "oversize Home read");
  await rejects(() => library.read("board.json", [], 2), "oversize state read");
  await rejects(() => library.store("board.json", ["中文"], 9), "oversize UTF-8 state write");
  require((await library.read("board.json", []))[0] === "one", "rejected write damaged old content");
  await library.store("reader-progress.json", {id:"a".repeat(64), page:2});
  await seed("system/cache/ui/1", "abc");
  await seed("sandboxes/images/cache/image", "12345");
  await seed("sandboxes/books/cache/font", "abcdefg");
  await seed("sandboxes/images/business/cover", "business");
  await seed("sandboxes/images/storage/notes", "notes");
  require(!library.uninstallTiered, "live built-ins still offer destructive deletion");
  for (const [scope, app] of [
    [null], [false], [""], ["typo"], ["all_caches", "books"], ["system_caches", "images"],
    ["app_caches", "missing"], ["app_caches", "../books"], ["app_caches", ""],
    ["app_caches", 3], ["retained_app_sandbox", "books"]
  ]) {
    await rejects(() => library.cleanupCaches(scope, app), "invalid target " + JSON.stringify([scope,app]));
  }
  const before = await library.stats();
  const lookup = (stats, app) => stats.app_sandboxes.find(record => record.app === app);
  require(before.system.cache_bytes === 3, "system cache count");
  require(lookup(before, "books").cache_bytes === 7, "book cache count");
  require(lookup(before, "images").cache_bytes === 5, "image cache count");
  require(before.cavetto_home.file_count === 2 && before.cavetto_home.total_bytes === 21, "nested Home size");
  require(before.cavetto_home.entries.every(file => file.sha256.length === 64), "explicit file hashes");
  const summary = await library.stats(false);
  require(summary.cavetto_home.file_count === 2 && !("entries" in summary.cavetto_home), "UI summary");
  const receipts = [];
  async function clean(scope, app, expected, count, size) {
    const result = await library.cleanupCaches(scope, app);
    require(result.scope === expected && result.reclaimed_files === count &&
      result.reclaimed_bytes === size && result.cavetto_home_untouched, JSON.stringify(result));
    receipts.push(result);
  }
  await clean("app_caches", "images", "app_caches:images", 1, 5);
  const middle = await library.stats();
  require(middle.system.cache_bytes === 3 && lookup(middle, "books").cache_bytes === 7, "overbroad app cleanup");
  require(lookup(middle, "images").cache_bytes === 0, "missed selected app");
  await clean("system_caches", null, "system_caches", 1, 3);
  await clean("apps", undefined, "app_caches:all", 1, 7);
  await clean("caches", null, "all_caches", 0, 0);
  const after = await library.stats();
  require(lookup(after, "images").business_bytes === 8 && lookup(after, "images").storage_bytes === 5, "app data changed");
  require(JSON.stringify(before.cavetto_home) === JSON.stringify(after.cavetto_home), "Home contents changed");
  require((await library.list()).length === 2, "nested Home listing");
  require((await library.read("board.json", []))[0] === "one", "Board changed");
  require((await library.read("books.json", {})).page === 7, "Books changed");
  const attempt = await Promise.allSettled(["left", "right"].map(value =>
    library.writeHome("Archive/exclusive.txt", bytes(value))));
  require(attempt.filter(result => result.status === "fulfilled").length === 1, "overlapping writer conflict");
  library.close?.();
  if (opfs) {
    await seed("Documents/main.txt", "old conflicting copy");
    await seed("Documents/migrated.txt", "migrated bytes");
  } else db.close();
  const restored = await openLibrary(id);
  const read = async path => decoder.decode(await restored.readHome(path));
  require((await restored.read("reader-progress.json", null, 4096)).page === 2, "Reader progress lost");
  require(await read("Documents/main.txt") === "my document", "current copy lost");
  require(await read("Documents/images/photo.png") === "file bytes", "nested file lost");
  if (opfs) {
    const legacy = await root.getDirectoryHandle("Documents");
    const conflict = await (await legacy.getFileHandle("main.txt")).getFile();
    require(await conflict.text() === "old conflicting copy", "legacy conflict deleted");
    require(await read("Documents/migrated.txt") === "migrated bytes", "migration failed");
    await rejects(() => legacy.getFileHandle("migrated.txt"), "verified migration left old copy");
  }
  for (let i = 0; i < 100; i++) {
    await restored.writeHome("Imports/asset-" + i + ".png", bytes(String(i)));
  }
  await restored.writeHome("a/b/c/d/hidden-by-depth.png", bytes("excluded"));
  const images = await restored.scanHome(["png"], 1024);
  require(images.length === 101 && images.includes("Imports/asset-99.png"), "image scan stopped too early");
  let saveRecoveryCases = 0;
  if (opfs) {
    const proto = FileSystemFileHandle.prototype;
    const originalCreate = proto.createWritable;
    const moveDescriptor = Object.getOwnPropertyDescriptor(proto, "move");
    const documents = await (await root.getDirectoryHandle("home")).getDirectoryHandle("Documents");
    const payload = bytes("retry preserves the original content");
    const hash = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", payload)),
      byte => byte.toString(16).padStart(2, "0")).join("");
    const originalMove = proto.move;
    const directoryProto = FileSystemDirectoryHandle.prototype;
    const originalRemove = directoryProto.removeEntry;
    const disableMove = () => Object.defineProperty(proto, "move", {configurable:true, value:undefined});
    const restoreMove = () => {
      if (moveDescriptor) Object.defineProperty(proto, "move", moveDescriptor);
      else delete proto.move;
    };
    const saveArticle = name => navigator.locks.request(restored.lock, () =>
      restored.save("Documents", {file:"Documents/" + name, name, sha256:hash, bytes:new Uint8Array(payload)}, () => {}));
    try {
      const canMove = typeof originalMove === "function";
      for (const fallback of canMove ? [false, true] : [true]) {
        if (fallback) disableMove();
        // Without move the public file is committed at close. With move it
        // stays in a hidden directory until the move itself succeeds.
        const phases = ["create", "write", "close", ...(fallback ? [] : ["move"]), "after-commit"];
        for (const phase of phases) {
          for (const article of [false, true]) {
            const leaf = `retry-${saveRecoveryCases++}.txt`;
            const path = "Documents/" + leaf;
            const committed = phase === "after-commit";
            let injected = false;
            const fail = () => {
              injected = true;
              throw Error("injected " + phase + " failure");
            };
            if (phase === "move" || (committed && !fallback)) {
              proto.move = async function(...args) {
                if (this.name !== leaf) return originalMove.apply(this, args);
                if (committed) await originalMove.apply(this, args);
                fail();
              };
            } else {
              proto.createWritable = async function(...args) {
                if (this.name !== leaf) return originalCreate.apply(this, args);
                if (phase === "create") fail();
                const stream = await originalCreate.apply(this, args);
                const method = committed ? "close" : phase;
                const original = stream[method].bind(stream);
                stream[method] = async (...params) => {
                  if (committed) await original(...params);
                  fail();
                };
                return stream;
              };
            }
            if (article) {
              const result = await saveArticle(leaf);
              require(result.status === (committed ? "unknown" : "failed"), "incorrect Article result for " + phase);
            } else await rejects(() => restored.writeHome(path, payload), "Home first write failure");
            require(injected, "save failure injection did not run: " + phase);
            proto.createWritable = originalCreate;
            if (!fallback) restoreMove();
            if (!committed) {
              await rejects(() => documents.getFileHandle(leaf), "failed write left a public file");
              if (article) require((await saveArticle(leaf)).status === "saved", "Article retry was blocked");
              else await restored.writeHome(path, payload);
            } else if (article) {
              require((await saveArticle(leaf)).status === "conflict", "retry replaced an unacknowledged Article");
            }
            await rejects(() => restored.writeHome(path, bytes("replacement")), "existing file protection");
            require(decoder.decode(await restored.readHome(path)) === decoder.decode(payload), "published bytes differ");
          }
        }
        const empty = "Documents/preexisting-empty-" + fallback + ".txt";
        await restored.writeHome(empty, new ArrayBuffer(0));
        await rejects(() => restored.writeHome(empty, payload), "preexisting empty file");
        require((await restored.readHome(empty)).byteLength === 0, "existing empty file was replaced");
        restoreMove();
      }

      // The direct writer must try to remove its empty placeholder even when
      // abort fails. Neither cleanup failure may hide the original write error.
      disableMove();
      const leaf = "cleanup-failed-publication.txt";
      const publication = Error("injected publication failure");
      let rollbackDenied = false;
      proto.createWritable = async function(...args) {
        const stream = await originalCreate.apply(this, args);
        if (this.name === leaf) {
          const abort = stream.abort.bind(stream);
          stream.write = async () => { throw publication; };
          stream.abort = async () => { await abort(); throw Error("injected abort failure"); };
        }
        return stream;
      };
      directoryProto.removeEntry = async function(entry, ...args) {
        if (entry === leaf && this.name === "Documents") {
          rollbackDenied = true;
          throw Error("injected rollback failure");
        }
        return originalRemove.call(this, entry, ...args);
      };
      let failure;
      try { await restored.writeHome("Documents/" + leaf, payload); }
      catch (error) { failure = error; }
      require(rollbackDenied && failure?.cause === publication && failure.cleanupIncomplete === true &&
        failure.cleanupFailures.some(error => error.step === "abort" && error.message === "injected abort failure"),
        "cleanup masked the original write failure or skipped public rollback");
      directoryProto.removeEntry = originalRemove;
      proto.createWritable = originalCreate;
      require((await restored.readHome("Documents/" + leaf)).byteLength === 0, "failed rollback exposed partial bytes");
      await documents.removeEntry(leaf);

      // A successful move stays committed even if the empty staging directory
      // cannot be removed. The no-move fallback has no staging directory.
      restoreMove();
      if (canMove) {
        for (const article of [false, true]) {
          const leaf = `cleanup-success-${article}.txt`;
          const path = "Documents/" + leaf;
          let denied;
          directoryProto.removeEntry = async function(entry, ...args) {
            if (entry.startsWith(".cavetto-") && this.name === "Documents") {
              denied = entry;
              throw Error("injected temporary cleanup failure");
            }
            return originalRemove.call(this, entry, ...args);
          };
          if (article) {
            require((await saveArticle(leaf)).status === "saved", "temporary cleanup hid committed Article result");
          } else await restored.writeHome(path, payload);
          require(denied, "temporary cleanup failure was not injected");
          require(decoder.decode(await restored.readHome(path)) === decoder.decode(payload), "cleanup affected public bytes");
          directoryProto.removeEntry = originalRemove;
          await documents.removeEntry(denied);
        }
      }
      for await (const [name] of documents.entries()) {
        require(!name.startsWith(".cavetto-"), "failed write left a hidden temporary file");
      }
    } finally {
      directoryProto.removeEntry = originalRemove;
      proto.createWritable = originalCreate;
      restoreMove();
    }
  }
  const first = "a".repeat(64);
  const second = "b".repeat(64);
  const third = "c".repeat(64);
  const board = () => restored.read("board.json", []);
  await restored.store("board.json", [first]);
  await restored.storeBoard([first], [first, second]);
  require(JSON.stringify(await board()) === JSON.stringify([first, second]), "Board update lost data");
  for (const replacement of [[third], [], {damaged:true}]) {
    await restored.store("board.json", replacement);
    await rejects(() => restored.storeBoard([first, second], [first]), "stale Board mutation");
    require(JSON.stringify(await board()) === JSON.stringify(replacement), "stale page replaced external Board");
  }
  if (opfs) {
    const dir = await root.getDirectoryHandle("sandboxes");
    const app = await dir.getDirectoryHandle("staging-board");
    await (await app.getDirectoryHandle("business")).removeEntry("board.json");
  } else {
    const external = await new Promise((resolve, reject) => {
      const request = indexedDB.open(name);
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    await new Promise((resolve, reject) => {
      const tx = external.transaction("state", "readwrite");
      tx.objectStore("state").delete("sandboxes/staging-board/business/board.json");
      tx.oncomplete = resolve;
      tx.onabort = () => reject(tx.error);
    });
    external.close();
  }
  await rejects(() => restored.storeBoard([first], [second]), "deleted Board");
  require((await board()).length === 0, "stale page recreated deleted Board");
  await restored.storeBoard([], [first]);
  const writers = await Promise.allSettled([
    restored.storeBoard([first], [first, second]),
    restored.storeBoard([first], [first, third]),
  ]);
  require(writers.filter(result => result.status === "fulfilled").length === 1, "Board writers both committed");
  require((await board()).length === 2, "Board winner was lost");
  await restored.storeBoard(await board(), []);
  require((await board()).length === 0, "explicit empty Board was rejected");
  restored.close?.();
  return {backend:library.backend, home:before.cavetto_home, receipts, imageCandidates:images.length,
    boardRecovery:"replacement, empty, damaged, deletion and concurrent writers", saveRecoveryCases};
}
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--browser", default="chromium", choices=["chromium", "firefox", "webkit"])
    parser.add_argument("--executable", help="optional path to an installed browser")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    origin = "http://127.0.0.1:18876/"
    modules = {path.name: read_asset(path)
               for path in (WEB / f"cavetto-{name}.js" for name in MODULES)}
    source = modules.pop("cavetto-foundation.js")
    report = {"adapter_sha256": hashlib.sha256(source).hexdigest(),
              "video_sha256": {}, "cases": []}

    def serve(route):
        if route.request.url == origin:
            route.fulfill(content_type="text/html", body="<!doctype html><title>Web storage</title>")
        elif route.request.url == origin + "library.js":
            route.fulfill(content_type="text/javascript", body=source)
        elif (key := route.request.url.removeprefix(origin)) in modules:
            # Keep the existing report key for the modules actually requested.
            report["video_sha256"][key] = hashlib.sha256(modules[key]).hexdigest()
            route.fulfill(content_type="text/javascript", body=modules[key])
        else:
            route.abort()

    with sync_playwright() as playwright:
        browser = getattr(playwright, args.browser).launch(executable_path=args.executable)
        report.update(browser=args.browser, version=browser.version)
        for fallback in (False, True):
            context = browser.new_context()
            context.route("**/*", serve)
            page = context.new_page()
            if fallback:
                page.add_init_script("Object.defineProperty(navigator,'locks',{value:undefined});")
            page.goto(origin)
            result = page.evaluate(SCENARIO)
            expected = "IndexedDB" if fallback else "OPFS"
            if result["backend"] != expected:
                raise RuntimeError(f"{expected} not available in this browser")
            report["cases"].append(result)
            context.close()
        browser.close()
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print("PASS", args.browser, report["version"], "OPFS and IndexedDB")


if __name__ == "__main__":
    main()
