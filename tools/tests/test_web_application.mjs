import assert from "node:assert/strict";
import {getEventListeners} from "node:events";
import test from "node:test";
import {setImmediate} from "node:timers/promises";
import {open} from "./web-application.mjs";

for (const phase of ["compile", "init", "prepare"]) {
  test(`pagehide while waiting for ${phase} never publishes the incoming workspace`, async () => {
    const page = await open(phase);
    assert.equal(page.count(phase), 1);
    page.fire("pagehide");
    await setImmediate();
    assert.equal(page.count("release"), 0);
    page.resume();
    await setImmediate();
    assert.equal(page.count("init"), phase === "compile" ? 0 : 1);
    assert.equal(page.count("start"), phase === "prepare" ? 1 : 0);
    assert.equal(page.count("close"), phase === "prepare" ? 1 : 0);
    if (phase === "prepare") assert.deepEqual(page.calls.slice(-2), ["close", "release"]);
    assert.equal(page.count("commit"), 0);
    assert.equal(page.count("release"), 1);
    assert.equal(page.timers.size, 0);
    assert.ok(page.get("#retry").hidden);
  });
}

for (const reason of ["pagehide", "runepanic"]) {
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

for (const reason of ["timeout", "runepanic", "pagehide then timeout"]) {
  test(`${reason} keeps ownership until the preparing candidate closes`, async () => {
    const page = await open("prepare");
    assert.equal(page.count("prepare"), 1);
    const [expire] = page.timers;
    if (reason.startsWith("pagehide")) page.fire("pagehide");
    if (reason === "runepanic") page.fire(reason);
    else expire();
    await setImmediate();
    assert.equal(page.count("release"), 0);
    const retry = page.get("#retry");
    const hidden = reason.startsWith("pagehide");
    assert.equal(retry.hidden, hidden);
    retry.dispatchEvent(new Event("click"));
    retry.dispatchEvent(new Event("click"));
    assert.equal(page.count("reload"), hidden ? 0 : 1);
    page.resume();
    await setImmediate();
    assert.deepEqual(page.calls.slice(-2), ["close", "release"]);
    assert.equal(page.count("close"), 1);
    assert.equal(page.count("commit"), 0);
  });
}

test("first-frame timeout offers retry while closing the accepted workspace", async () => {
  const page = await open("close");
  assert.equal(page.count("commit"), 1);
  for (const expire of page.timers) expire();
  await setImmediate();
  assert.equal(page.count("close"), 1);
  assert.equal(page.count("release"), 0);
  assert.ok(!page.get("#retry").hidden);
  page.fire("pagehide");
  await setImmediate();
  assert.equal(page.count("release"), 0);
  page.finish();
  await setImmediate();
  assert.deepEqual(page.calls.slice(-2), ["close", "release"]);
});

for (const reason of ["timeout", "pagehide"]) {
  test(`a stalled SpiderMonkey download releases the site on ${reason} and remains shared`, async () => {
    const page = await open("engine");
    assert.equal(page.count("compile"), 1);
    const cached = page.engine();
    if (reason === "timeout") page.timeout();
    else page.fire(reason);
    await setImmediate();
    assert.equal(page.count("release"), 1);
    assert.equal(page.get("#retry").hidden, reason === "pagehide");
    page.resume();
    await setImmediate();
    assert.equal(page.count("engine"), 1);
    assert.equal(page.count("init"), 0);
    assert.equal(page.engine(), cached);
    assert.equal(await cached, "/pkg/cavetto_spidermonkey.wasm");
  });
}

test("a reload stops waiting for compilation without cancelling the shared engine", async () => {
  const page = await open("engine");
  const cached = page.engine();
  const coordinator = new page.Coordinator(() => {});
  const results = [];
  coordinator.onmessage = ({data}) => results.push(data);
  coordinator.postMessage({type:"hot_reload", id:1, candidate:{}, prepareUntilMs:Date.now() + 10000});
  coordinator.postMessage({type:"read_providers", id:2});
  await setImmediate();
  assert.equal(results.length, 0);
  page.expirePreparation();
  await setImmediate();
  assert.deepEqual(results.map(({id, ok}) => [id, ok]), [[1, false], [2, false]]);
  assert.match(results[0].error, /expired|deadline/);
  assert.match(results[1].error, /Unsupported/);
  assert.equal(coordinator.mailboxUsage.peakBytes, 0);
  page.resume();
  await setImmediate();
  assert.equal(page.engine(), cached);
  assert.equal(await cached, "/pkg/cavetto_spidermonkey.wasm");
  assert.equal(page.count("engine"), 1);
  assert.equal(results.length, 2);
  page.fire("pagehide");
});

for (const phase of ["poll", "action", "recovery"]) {
  test(`retiring a coordinator drains an in-flight ${phase} without publishing its result`, async () => {
    const page = await open(phase);
    const coordinator = new page.Coordinator(() => {}, null, {open:async () => ({feed:true})});
    const output = [];
    coordinator.onmessage = ({data}) => output.push(data.type);
    coordinator.onerror = () => output.push("error");
    coordinator.postMessage({type:"init"});
    await setImmediate();
    assert.deepEqual(output, ["emit", "ready"]);
    if (phase === "poll") page.wake();
    else coordinator.postMessage({type:"dispatch_events", events:[{scene_revision:4}], id:3});
    await setImmediate();
    assert.equal(page.count(phase), 1);
    const draining = coordinator.closeWorkspace();
    assert.equal(draining, coordinator.closeWorkspace());
    page.resume();
    await draining;
    assert.deepEqual(output, ["emit", "ready"]);
    assert.equal(page.count("close"), 1);
    page.fire("pagehide");
  });
}

test("panic retires scheduled and late provider wakes before polling", async () => {
  const page = await open();
  page.frame();
  await setImmediate();
  page.wake();
  await setImmediate();
  assert.equal(page.count("poll"), 1);
  const read = assert.rejects(page.readFeed(), {name:"AbortError"});
  page.wake();
  page.fire("runepanic");
  page.wake();
  await setImmediate();
  page.wake();
  await setImmediate();
  assert.equal(page.count("poll"), 1);
  assert.equal(page.count("cancel-feed"), 1);
  await read;
  assert.equal(page.count("close"), 1);
  assert.equal(page.count("release"), 0);
  page.fire("pagehide");
  await setImmediate();
  assert.deepEqual(page.calls.slice(-2), ["close", "release"]);
});

test("a failed close keeps recovery visible and does not admit another tab", async () => {
  const page = await open("close");
  page.fire("runepanic");
  await setImmediate();
  assert.equal(page.count("close"), 1);
  page.failClose(new Error("unavailable"));
  await setImmediate();
  assert.ok(!page.get("#retry").hidden);
  assert.equal(page.count("release"), 0);
  page.fire("pagehide");
  await setImmediate();
  assert.equal(page.count("release"), 1);
});

test("a discarded candidate must close successfully before releasing a live page", async () => {
  const page = await open("pending-close");
  page.fire("runepanic");
  page.resume();
  await setImmediate();
  assert.equal(page.count("close"), 1);
  assert.equal(page.count("release"), 0);
  page.failClose(new Error("busy"));
  await setImmediate();
  assert.equal(page.count("release"), 0);
  assert.ok(!page.get("#retry").hidden);
  page.fire("pagehide");
  await setImmediate();
  assert.equal(page.count("release"), 1);
  assert.equal(page.count("commit"), 0);
});
