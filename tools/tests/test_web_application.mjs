import assert from "node:assert/strict";
import {getEventListeners} from "node:events";
import test from "node:test";
import {setImmediate} from "node:timers/promises";
import {open} from "./web-application.mjs";
import {siteWorkerTests} from "./web-site-workers.mjs";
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

coordinatorTests();
siteWorkerTests();

test("workspace close drains resources registered during shutdown and cleanup", async () => {
  const page = await open("close");
  const {track} = page.resources.packageReview();
  const write = Promise.withResolvers();
  const cleanup = Promise.withResolvers();
  page.fire("pagehide");
  await setImmediate();
  assert.equal(page.count("close"), 1);
  track(write.promise);
  page.finish();
  await setImmediate();
  assert.equal(page.count("release"), 0);
  track(cleanup.promise);
  write.resolve();
  await setImmediate();
  assert.equal(page.count("release"), 0);
  cleanup.reject(Error("cancelled"));
  await setImmediate();
  assert.equal(page.count("release"), 1);
});

test("a panic while reading initial host support stops before starting a workspace", async () => {
  const reads = [];
  const page = await open("snapshot-panic", performance, {resource:path => { reads.push(path); }});
  assert.equal(page.count("start"), 1);
  assert.deepEqual(reads, []);
  assert.equal(page.count("prepare"), 0);
  assert.equal(page.count("release"), 1);
  assert.ok(!page.get("#retry").hidden);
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
