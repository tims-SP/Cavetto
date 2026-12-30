import assert from "node:assert/strict";
import test from "node:test";
import {setImmediate} from "node:timers/promises";
import {open} from "./web-application.mjs";

export function workspaceCloseTests() {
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

  test("a failed input release before the first frame cannot start the workspace", async () => {
    const page = await open();
    page.failOn("free");
    page.click();
    page.frame();
    await setImmediate();
    assert.equal(page.count("free"), 1);
    assert.equal(page.count("resolve"), 0);
    assert.equal(page.count("close"), 1);
    assert.equal(page.get("#retry").hidden, false);
    assert.equal(page.count("release"), 0);
    page.fire("pagehide");
    await setImmediate();
    assert.equal(page.count("release"), 1);
  });

  test("an unsafe revision cannot complete the first frame", async () => {
    const page = await open();
    page.frame(BigInt(Number.MAX_SAFE_INTEGER) + 1n);
    await setImmediate();
    assert.equal(page.get("#retry").hidden, false);
    assert.equal(page.count("close"), 1);
    page.fire("pagehide");
  });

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
}
