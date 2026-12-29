import assert from "node:assert/strict";
import test from "node:test";
import {Worker, boot, openPreview, settle} from "./web-startup.mjs";

for (const [backend, storage, indexedDB] of [
  ["OPFS alone", {getDirectory() {}}, undefined],
  ["IndexedDB without OPFS", {}, {open() {}}],
  ["IndexedDB without StorageManager", undefined, {open() {}}],
]) {
  test(`workspace accepts ${backend} and holds its writer lock until pagehide`, async () => {
    const state = await boot({active: new Worker("activated"), navigator: {storage}, indexedDB});
    assert.deepEqual(state.events, ["register", "launch"]);
    assert.ok(state.elements.get("#startup").attrs.has("hidden"));
    assert.ok(state.elements.get("#retry").attrs.has("hidden"));
    assert.equal(state.released, false);
    state.window.dispatchEvent(new Event("pagehide"));
    await settle();
    assert.ok(state.released);
  });
}

test("missing worker or cancellation support fails before registration", async () => {
  for (const globals of [
    {Worker:undefined}, {AbortController:undefined}, {AbortSignal:undefined},
    {AbortSignal:{any:AbortSignal.any}}, {AbortSignal:{}},
  ]) {
    const state = await boot({globals});
    assert.deepEqual(state.events, []);
    assert.equal(state.released, false);
    assert.match(state.elements.get("#status").textContent, /Update your browser/);
    const retry = state.elements.get("#retry");
    assert.equal(retry.attrs.has("hidden"), false);
    retry.dispatchEvent(new Event("click"));
    retry.dispatchEvent(new Event("click"));
    assert.deepEqual(state.events, ["reload"]);
  }
});

for (const [missing, options] of [
  ["both storage backends", {navigator: {storage: {}}}],
  ["StorageManager and IndexedDB", {navigator: {storage: undefined}}],
  ["Web Locks with OPFS", {navigator: {locks: undefined}}],
  ["Web Locks with IndexedDB", {navigator: {storage: undefined, locks: undefined}, indexedDB: {open() {}}}],
  ["a callable Web Locks request", {navigator: {locks: {request: true}}}],
  ["a callable OPFS directory", {navigator: {storage: {getDirectory: true}}}],
  ["a callable IndexedDB open", {navigator: {storage: undefined}, indexedDB: {}}],
  ["permission to inspect OPFS", {navigator: {storage: {
    get getDirectory() { throw new DOMException("Site data denied", "SecurityError"); },
  }}}],
  ["isolation with IndexedDB", {navigator: {storage: undefined}, indexedDB: {}, isolated: false}],
  ["isolation indicator", {noIsolationProperty: true}],
]) {
  test(`workspace rejects missing ${missing} before registration`, async () => {
    const state = await boot({...options, active: new Worker("activated")});
    assert.deepEqual(state.events, []);
    assert.equal(state.elements.get("#startup").attrs.has("hidden"), false);
    assert.match(state.elements.get("#status").textContent, options.isolated === false || options.noIsolationProperty
      ? /browser isolation/ : /Web Locks and private site storage/);
    assert.equal(state.elements.get("#retry").attrs.has("hidden"), false);
    assert.equal(state.timers.size, 0);
  });
}

test("first install activates before starting workspace workers",async()=>{
  const worker=new Worker("installing"),state=await boot({installing:worker});
  assert.deepEqual(state.events,["register"]);
  await state.advance(worker,"activating");assert.ok(!state.events.includes("launch"));
  await state.advance(worker,"activated");assert.deepEqual(state.events,["register","launch"]);
  assert.equal(state.timers.size,0);
});
test("activated worker starts without waiting for a controller",async()=>{
  const state=await boot({active:new Worker("activated")});
  assert.deepEqual(state.events,["register","launch"]);assert.equal(state.timers.size,0);
});
test("failed activation warns and releases startup",async()=>{
  const worker=new Worker("installing"),state=await boot({installing:worker});
  await state.advance(worker,"redundant");
  assert.deepEqual(state.events,["register","launch"]);
  assert.match(state.elements.get("#notice span").textContent,/Offline use is unavailable/);
  assert.match(state.elements.get("#notice span").textContent,/Reopen Cavetto online to retry/);
  assert.equal(state.timers.size,0);
});
for (const dismissed of [true, false]) {
  test(`late first-install failure respects a ${dismissed ? "dismissed" : "newer"} notification`, async () => {
    const worker = new Worker("installing"), callbacks = {};
    const state = await boot({installing: worker, onLaunch: value => Object.assign(callbacks, value)});
    await state.expire();
    if (dismissed) state.elements.get("#notice button").dispatchEvent(new Event("click"));
    else callbacks.warn("Could not save this document");
    const text = state.elements.get("#notice span").textContent;
    await state.advance(worker, "redundant");
    assert.equal(state.elements.get("#notice span").textContent, text);
    assert.equal(state.elements.get("#notice").attrs.has("hidden"), dismissed);
    assert.deepEqual(state.events, ["register", "launch"]);
    assert.equal(state.timers.size, 0);
  });
}
test("a failed update keeps the active offline version available", async () => {
  const worker = new Worker("installing");
  const state = await boot({active: new Worker("activated"), installing: worker});
  await state.advance(worker, "redundant");
  assert.match(state.elements.get("#notice span").textContent, /Update failed. This version is still available/);
  assert.deepEqual(state.events, ["register", "launch"]);
});

test("stalled activation has a bounded online fallback",async()=>{
  const worker=new Worker("installing"),state=await boot({installing:worker});
  assert.ok(!state.events.includes("launch"));assert.equal(state.timers.size,1);
  await state.expire();assert.deepEqual(state.events,["register","launch"]);
  const notice = state.elements.get("#notice");
  assert.ok(!notice.attrs.has("hidden"));
  await state.advance(worker,"activating");
  assert.ok(!notice.attrs.has("hidden"));
  await state.advance(worker,"activated");assert.equal(state.events.filter(x=>x==="launch").length,1);
  assert.ok(notice.attrs.has("hidden"));
  assert.equal(state.timers.size, 0);
});

test("late registration recovers only after activation and never starts a second deadline", async () => {
  const delay = Promise.withResolvers(), worker = new Worker("installing");
  const state = await boot({registrationDelay: delay.promise, installing: worker});
  await state.expire();
  assert.deepEqual(state.events, ["register", "launch"]);
  delay.resolve();
  await settle();
  assert.equal(state.timers.size, 0);
  assert.ok(!state.elements.get("#notice").attrs.has("hidden"));
  await state.advance(worker, "activated");
  assert.ok(state.elements.get("#notice").attrs.has("hidden"));
  assert.deepEqual(state.events, ["register", "launch"]);
});

for (const after of ["new warning", "pagehide", "failure"]) {
  test(`late offline setup preserves the visible notice after ${after}`, async () => {
    const worker = new Worker("installing"), callbacks = {};
    const state = await boot({installing: worker, onLaunch: value => Object.assign(callbacks, value)});
    await state.expire();
    if (after === "new warning") callbacks.warn("Could not save this document");
    if (after === "pagehide") state.window.dispatchEvent(new Event("pagehide"));
    await state.advance(worker, after === "failure" ? "redundant" : "activated");
    assert.ok(!state.elements.get("#notice").attrs.has("hidden"));
    const text = state.elements.get("#notice span").textContent;
    if (after === "new warning") assert.equal(text, "Could not save this document");
    else assert.match(text, /Offline (use is unavailable|setup failed)/);
    assert.deepEqual(state.events, ["register", "launch"]);
    assert.equal(state.timers.size, 0);
    assert.equal(state.released, after === "pagehide");
  });
}
test("registration failure cannot permanently block workspace",async()=>{
  const state=await boot({registrationFails:true});
  assert.deepEqual(state.events,["register","launch"]);
  assert.match(state.elements.get("#notice span").textContent,/Offline use is unavailable/);
});
test("no service worker support still permits online startup",async()=>{
  const state=await boot({missingServiceWorker:true});
  assert.deepEqual(state.events,["launch"]);assert.equal(state.timers.size,0);
});
test("existing activated generation keeps waiting update untouched",async()=>{
  const state=await boot({active:new Worker("activated"),waiting:new Worker("installed")});
  assert.deepEqual(state.events,["register","launch"]);
  assert.match(state.elements.get("#notice span").textContent,/Update ready/);
  assert.equal(state.registration.waiting.state,"installed");
});
test("registration with no usable worker falls back without waiting",async()=>{
  const state=await boot();assert.deepEqual(state.events,["register","launch"]);
  assert.equal(state.timers.size,0);
});

test("stalled registration also has a bounded fallback",async()=>{
  const state=await boot({registrationNever:true});
  assert.deepEqual(state.events,["register"]);assert.equal(state.timers.size,1);
  await state.expire();assert.deepEqual(state.events,["register","launch"]);
});

test("workspace callbacks report only to the live page", async () => {
  const callbacks = {};
  const state = await boot({active: new Worker("activated"), onLaunch: value => Object.assign(callbacks, value)});
  callbacks.warn("live notice");
  assert.equal(state.elements.get("#notice span").textContent, "live notice");
  state.window.dispatchEvent(new Event("pagehide"));
  await settle();
  callbacks.warn("late notice");
  callbacks.fail("late failure");
  assert.equal(state.elements.get("#notice span").textContent, "live notice");
  assert.equal(state.elements.get("#status").textContent, "");
  assert.ok(state.elements.get("#retry").attrs.has("hidden"));
});

test("a stop after the first frame keeps recovery visible while launch settles", async () => {
  const frame = Promise.withResolvers(), callbacks = {};
  const state = await boot({
    active: new Worker("activated"), launch: frame.promise,
    onLaunch: value => Object.assign(callbacks, value),
  });
  // The host can stop once the frame is ready, before start() resumes.
  const message = "Cavetto stopped. Reopen the workspace to recover your saved changes.";
  frame.resolve();
  callbacks.fail(message);
  await settle();
  const retry = state.elements.get("#retry");
  assert.equal(state.elements.get("#startup").attrs.has("hidden"), false);
  assert.equal(state.elements.get("#status").textContent, message);
  assert.equal(retry.attrs.has("hidden"), false);
  assert.equal(state.released, false);
  retry.dispatchEvent(new Event("click"));
  retry.dispatchEvent(new Event("click"));
  assert.deepEqual(state.events, ["register", "launch", "reload"]);
  state.window.dispatchEvent(new Event("pagehide"));
  await settle();
  assert.equal(state.released, true);
});

test("a stalled workspace import releases the lock and ignores late modules", async () => {
  const load = Promise.withResolvers();
  const state = await boot({active: new Worker("activated"), load: load.promise});
  assert.deepEqual(state.events, ["register"]);
  assert.equal(state.released, false);
  assert.equal(state.timers.size, 1);
  assert.deepEqual([...state.timers.values()].map(timer => timer.delay), [60000]);
  await state.expire();
  assert.equal(state.released, true);
  assert.equal(state.timers.size, 0);
  const retry = state.elements.get("#retry");
  assert.equal(retry.attrs.has("hidden"), false);
  load.resolve();
  await settle();
  assert.deepEqual(state.events, ["register"]);
  retry.dispatchEvent(new Event("click"));
  assert.deepEqual(state.events, ["register", "reload"]);
});

for (const phase of ["import", "launch"]) {
  const loading = pending => boot({
    active: new Worker("activated"), [phase === "import" ? "load" : "launch"]: pending.promise,
  });
  const expected = phase === "launch" ? ["register", "launch"] : ["register"];
  test(`workspace ${phase} failure offers one retry and a fresh launch`, async () => {
    const pending = Promise.withResolvers();
    const state = await loading(pending);
    assert.deepEqual(state.events, expected);
    pending.reject(Error("unavailable resource"));
    await settle();
    assert.equal(state.released, true);
    assert.match(state.elements.get("#status").textContent, /Could not open Cavetto/);
    const retry = state.elements.get("#retry");
    assert.equal(retry.attrs.has("hidden"), false);
    retry.dispatchEvent(new Event("click"));
    retry.dispatchEvent(new Event("click"));
    assert.deepEqual(state.events, [...expected, "reload"]);
    const fresh = await boot({active: new Worker("activated")});
    assert.deepEqual(fresh.events, ["register", "launch"]);
    assert.ok(fresh.elements.get("#retry").attrs.has("hidden"));
  });

  test(`a late workspace ${phase} rejection leaves the departed page untouched`, async () => {
    const pending = Promise.withResolvers();
    const state = await loading(pending);
    state.window.dispatchEvent(new Event("pagehide"));
    await settle();
    assert.equal(state.released, phase === "import", "only a running launch must keep the writer lock");
    pending.reject(Error("late failure"));
    await settle();
    assert.ok(state.released);
    assert.equal(state.timers.size, 0);
    assert.equal(state.elements.get("#status").textContent, "");
    const retry = state.elements.get("#retry");
    assert.ok(retry.attrs.has("hidden"));
    retry.dispatchEvent(new Event("click"));
    assert.deepEqual(state.events, expected);
  });
}

for (const phase of ["registration", "activation", "import", "launch"]) {
  test(`pagehide during ${phase} retires the workspace and releases its lock`,async()=>{
    const pending=Promise.withResolvers(), worker=new Worker("installing");
    const state=await boot({
      registrationNever:phase==="registration", installing:worker,
      active:phase==="activation"?null:new Worker("activated"),
      load:phase==="import"?pending.promise:undefined, launch:phase==="launch"?pending.promise:undefined,
    });
    const before=phase==="launch"?["register","launch"]:["register"];
    assert.deepEqual(state.events,before);
    assert.equal(state.released,false);
    state.window.dispatchEvent(new Event("pagehide"));
    await settle();
    // Do not admit another writer until an in-flight launch has settled.
    if(phase==="launch") assert.equal(state.released,false);
    pending.resolve();
    if(phase==="activation") await state.advance(worker,"activated");
    await settle();
    assert.deepEqual(state.events,before);
    assert.equal(state.released,true);
    assert.equal(state.timers.size,0);
  });
}

test("a superseded installation cannot overwrite a newer update notice",async()=>{
  const old=new Worker("installing"), current=new Worker("installing");
  const state=await boot({active:new Worker("activated"),installing:old});
  state.registration.installing=current;
  state.registration.dispatchEvent(new Event("updatefound"));
  current.change("installed");
  assert.match(state.elements.get("#notice span").textContent,/Update ready/);
  old.change("redundant");
  assert.match(state.elements.get("#notice span").textContent,/Update ready/);
});

for (const result of ["ready", "failed"]) {
  test(`Preview retires a late ${result} module before acquiring the controller`, async () => {
    const load = Promise.withResolvers();
    const page = await openPreview({load: load.promise});
    assert.deepEqual([...page.timers.values()], [30000]);
    page.window.dispatchEvent(new Event("pagehide"));
    if (result === "ready") load.resolve();
    else load.reject(Error("missing module"));
    await settle();
    assert.deepEqual(page.events, []);
    assert.equal(page.errors.length, 0);
    assert.equal(page.status.textContent, "");
    assert.equal(page.timers.size, 0);
  });
}

test("a stalled Preview import retires on navigation and restores once from the page cache", async () => {
  const page = await openPreview({load: new Promise(() => {})});
  page.window.dispatchEvent(new Event("pagehide"));
  await settle();
  assert.equal(page.timers.size, 0);
  page.window.dispatchEvent(Object.assign(new Event("pageshow"), {persisted: true}));
  assert.deepEqual(page.events, ["reload"]);
});

test("Preview keeps modified links native and a normal retry retires the pending import", async () => {
  const load = Promise.withResolvers();
  const page = await openPreview({load: load.promise});
  const otherTab = Object.assign(new Event("click", {cancelable: true}), {ctrlKey: true});
  assert.ok(page.retry.dispatchEvent(otherTab));
  await settle();
  assert.equal(page.timers.size, 1);
  page.click();
  page.click();
  load.resolve();
  await settle();
  assert.equal(page.timers.size, 0);
  assert.deepEqual(page.events, ["reload"]);
});

for (const phase of ["missing", "timeout", "launch"]) {
  test(`Preview ${phase} failure offers one retry and a fresh page can start`, async () => {
    const pending = Promise.withResolvers();
    const page = await openPreview(phase === "launch"
      ? {launch: fail => pending.promise.catch(error => { fail(error); throw error; })}
      : {load: pending.promise});
    if (phase === "timeout") {
      assert.deepEqual([...page.timers.values()], [30000]);
      for (const expire of page.timers.keys()) expire();
      await settle();
      pending.resolve();
    } else pending.reject(Error("could not open runtime"));
    await settle();
    assert.equal(page.timers.size, 0);
    assert.equal(page.errors.length, 1);
    assert.equal(page.title.textContent, "Preview could not start");
    assert.match(page.status.textContent, phase === "launch" ? /open runtime/ : /JavaScript modules/);
    assert.equal(page.retry.textContent, "Try again");
    page.click();
    page.click();
    assert.deepEqual(page.events, phase === "launch" ? ["start", "reload"] : ["reload"]);
    const fresh = await openPreview();
    assert.deepEqual(fresh.events, ["start"]);
    assert.equal(fresh.errors.length, 0);
  });
}

for (const interactive of [false, true]) {
  test(`Preview disconnect after painting, interactive=${interactive}, offers one retry`, async () => {
    const pending = Promise.withResolvers();
    const page = await openPreview({launch: fail => pending.promise.catch(error => { fail(error); throw error; })});
    page.panel.hidden = true;
    page.hud.inert = !interactive;
    pending.reject(Error("Preview controller closed"));
    await settle();
    assert.equal(page.title.textContent, interactive ? "Preview stopped" : "Preview could not start");
    assert.equal(page.status.textContent, "Preview controller closed");
    assert.equal(page.panel.hidden, false);
    assert.equal(page.hud.inert, true);
    assert.equal(page.errors.length, 1);
    assert.equal(page.retry.textContent, "Try again");
    page.click();
    page.click();
    assert.deepEqual(page.events, ["start", "reload"]);
  });
}

test("a late Preview launch failure cannot mark the departed page for retry", async () => {
  const pending = Promise.withResolvers();
  const page = await openPreview({launch: fail => pending.promise.catch(error => { fail(error); throw error; })});
  assert.deepEqual(page.events, ["start"]);
  page.window.dispatchEvent(new Event("pagehide"));
  pending.reject(Error("late failure"));
  await settle();
  assert.equal(page.errors.length, 0);
  assert.equal(page.status.textContent, "");
  assert.deepEqual(page.events, ["start"]);
});
