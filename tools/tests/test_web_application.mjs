import assert from "node:assert/strict";
import {getEventListeners} from "node:events";
import test from "node:test";
import {readFile} from "node:fs/promises";
import vm from "node:vm";
import {setImmediate} from "node:timers/promises";
import {open} from "./web-application.mjs";
import {siteWorkerTests} from "./web-site-workers.mjs";
import {workspaceCloseTests} from "./web-workspace-close.mjs";
import {coordinatorTests} from "./web-coordinator.mjs";

for (const reason of ["pagehide", "runepanic"]) {
  test(`${reason} cancels a built-in provider still waiting for its first reply`, async () => {
    const page = await open("workspace-boot");
    const worker = page.vmWorker();
    assert.ok(worker.mailbox);
    assert.equal(page.count("release"), 0);
    page.fire(reason);
    await setImmediate();
    assert.deepEqual(page.calls.slice(-2), ["stop-vm", "release"]);
    assert.equal(page.count("commit"), 0);
    assert.equal(page.timers.size, 0);
    assert.equal(worker.onmessage, null);
    assert.equal(page.get("#retry").hidden, reason === "pagehide");
  });

  test(`${reason} retires pending input, late batches and queued frames`, async () => {
    const page = await open("action");
    assert.equal(page.count("commit"), 1);
    page.frame(3);
    await setImmediate();
    assert.ok(!page.get("#startup").hidden);
    page.frame();
    await setImmediate();
    assert.ok(page.get("#startup").hidden);
    page.click();
    await setImmediate();
    assert.equal(page.count("action"), 1);
    page.click();
    page.frame();
    page.fire(reason);
    page.fire("runepanic");
    page.click();
    assert.equal(page.count("free"), 3);
    await setImmediate();
    assert.equal(page.count("release"), 0);
    assert.equal(page.count("close"), 1);
    page.resume();
    await setImmediate();
    assert.equal(page.count("close"), 1);
    assert.equal(page.count("commit"), 1);
    assert.equal(page.count("frame"), 2);
    assert.equal(page.count("free"), 3);
    assert.equal(page.count("resolve"), 1);
    assert.equal(page.count("release"), reason === "pagehide" ? 1 : 0);
    assert.equal(page.get("#retry").hidden, reason === "pagehide");
    assert.equal(getEventListeners(page.window, "runepanic").length, 0);
  });
}

test("a synchronous host error leaves no frame timeout or panic listener", async () => {
  const page = await open("error");
  assert.equal(page.count("start"), 1);
  assert.equal(page.count("release"), 1);
  assert.ok(!page.get("#retry").hidden);
  assert.equal(page.timers.size, 0);
  assert.equal(getEventListeners(page.window, "runepanic").length, 0);
});

for (const reason of ["pagehide", "timeout"]) {
  test(`${reason} while waiting for the first visible frame releases the lock`, async () => {
    const page = await open();
    assert.equal(page.count("commit"), 1);
    assert.equal(page.count("release"), 0);
    if (reason === "pagehide") page.fire(reason);
    else for (const expire of page.timers) expire();
    page.frame();
    await setImmediate();
    assert.equal(page.count("frame"), 0);
    assert.deepEqual(page.calls.slice(-2), ["close", "release"]);
    assert.equal(page.count("release"), 1);
    assert.equal(page.get("#retry").hidden, reason === "pagehide");
  });
}

test("a live input commits once and releases its handle before pagehide", async () => {
  const page = await open();
  page.frame();
  await setImmediate();
  page.click();
  await setImmediate();
  assert.equal(page.count("commit"), 2);
  assert.equal(page.count("free"), 1);
  page.fire("pagehide");
  await setImmediate();
  assert.equal(page.count("free"), 1);
  assert.equal(page.count("release"), 1);
});

test("a failed input release retires the workspace without retrying the same handle", async () => {
  const page = await open("close");
  page.frame();
  await setImmediate();
  page.failOn("free");
  page.click();
  await setImmediate();
  assert.equal(page.count("free"), 1);
  assert.equal(page.count("close"), 1);
  assert.equal(page.get("#retry").hidden, false);
  page.fire("pagehide");
  await setImmediate();
  assert.equal(page.count("release"), 0);
  page.finish();
  await setImmediate();
  assert.equal(page.count("free"), 1);
  assert.equal(page.count("release"), 1);
});

test("a failed input release during panic still frees later handles and drains the turn", async () => {
  const page = await open("action");
  page.frame();
  await setImmediate();
  page.click();
  await setImmediate();
  let freed = 0;
  page.window.__cavettoWebHostOnEvents("[]", {free() { freed++; }});
  page.failOn("free");
  page.fire("runepanic");
  assert.equal(freed, 1);
  assert.equal(page.get("#retry").hidden, false);
  page.fire("pagehide");
  await setImmediate();
  assert.equal(page.count("close"), 1);
  assert.equal(page.count("release"), 0);
  page.resume();
  await setImmediate();
  assert.equal(page.count("free"), 1);
  assert.equal(freed, 1);
  assert.equal(page.count("release"), 1);
});

test("site catalog is opt-in and binds the raw Worker reply to a separate, uncached download", async () => {
  const origin = "https://cavetto.invalid", root = origin + "/v1/apps";
  const row = {id:"org.example.notes", name:"Notes", publisher:"a".repeat(64), version:1,
    digest:"b".repeat(64), capabilities:["storage.app"]};
  const listing = new TextEncoder().encode(JSON.stringify({applications:[row]}));
  const packageBytes = new Uint8Array(65).fill(9);
  const requests = [];
  class HTMLMetaElement { content = "/v1/apps"; }
  const settings = [];
  const window = {};
  let declared = packageBytes.length, hash = row.digest;
  const context = vm.createContext({
    self:window, top:window, isSecureContext:true, location:new URL(origin), crypto, HTMLMetaElement,
    AbortSignal, AbortController, performance, Uint8Array,
    document:{visibilityState:"visible", querySelector:() => settings[0], querySelectorAll:() => settings},
    MutationObserver:class { observe() {} disconnect() {} },
    async fetch(url, options) {
      requests.push(url);
      assert.equal(options.method, "GET");
      assert.equal(options.mode, "same-origin");
      assert.equal(options.credentials, "omit");
      assert.equal(options.cache, "no-store");
      assert.equal(options.redirect, "error");
      assert.equal(options.referrerPolicy, "no-referrer");
      const index = url === root;
      const reply = new Response(index ? listing : packageBytes, {headers:{
        "Content-Type":index ? "application/json" : "application/octet-stream",
        "Content-Length":String(index ? listing.length : declared),
      }});
      return Object.defineProperty(reply, "url", {value:url});
    },
  });
  const source = new URL("../../platforms/web/site/app-catalog.js", import.meta.url);
  const module = new vm.SourceTextModule(await readFile(source, "utf8"), {context});
  await module.link(() => assert.fail("Unexpected catalog dependency"));
  await module.evaluate();
  const page = await open(undefined, performance, {appCatalog:module.namespace.appCatalog,
    verifyCatalog(bytes, key) {
      assert.deepEqual(bytes, listing);
      assert.equal(key, undefined);
    }});
  const review = () => page.resources.packageReview(null, async () => hash);
  assert.equal(review().catalog, null);
  settings.push(new HTMLMetaElement());
  const {catalog} = review();
  assert.deepEqual(requests, []);
  const session = new AbortController();
  const pending = catalog(session.signal);
  await setImmediate();
  assert.equal(page.count("begin-2"), 1);
  page.reply(2, [row]);
  const [selection] = await pending;
  assert.deepEqual(requests, [root]);
  assert.ok(Object.isFrozen(selection.info) && Object.isFrozen(selection.info.capabilities));
  assert.deepEqual(new Uint8Array(await selection.download()), packageBytes);
  assert.deepEqual(requests, [root, root + "/org.example.notes/1"]);
  hash = "c".repeat(64);
  await assert.rejects(selection.download(), /digest mismatch/);
  declared += 1;
  await assert.rejects(selection.download(), /Incomplete/);
  session.abort();
  const count = requests.length;
  await assert.rejects(selection.download());
  assert.equal(requests.length, count);
  page.fire("pagehide");
});

workspaceCloseTests();
coordinatorTests();
siteWorkerTests();
