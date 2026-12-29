import assert from "node:assert/strict";
import test from "node:test";
import {setImmediate} from "node:timers/promises";
import {open} from "./web-application.mjs";

export function coordinatorTests() {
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

  for (const fault of ["frame", "commit"]) {
    test(`a failed ${fault} retires the workspace and its pending input only once`, async () => {
      const page = await open("close");
      page.frame();
      await setImmediate();
      assert.ok(page.get("#startup").hidden);
      page.failOn(fault);
      page.click();
      if (fault === "frame") page.frame();
      await setImmediate();
      assert.equal(page.count("free"), 1);
      assert.equal(page.count("close"), 1);
      assert.equal(page.get("#retry").hidden, false);
      assert.equal(page.count("release"), 0);
      const attempts = page.count(fault);
      page.fire("runepanic");
      page.frame();
      page.click();
      await setImmediate();
      assert.equal(page.count(fault), attempts);
      assert.equal(page.count("free"), 2);
      page.finish();
      page.fire("pagehide");
      await setImmediate();
      assert.equal(page.count("close"), 1);
      assert.equal(page.count("release"), 1);
    });
  }

  test("failure on the first media frame retires the workspace without waiting for timeout", async () => {
    const page = await open();
    page.failOn("frame");
    page.frame();
    await setImmediate();
    assert.equal(page.get("#retry").hidden, false);
    assert.equal(page.count("release"), 1);
    assert.equal(page.count("close"), 1);
    assert.equal(page.timers.size, 0);
  });

  for (const phase of ["compile", "init"]) {
    test(`a late Rune ${phase} cannot start an expired workspace`, async () => {
      const page = await open(phase);
      assert.equal(page.count(phase), 1);
      page.timeout();
      await setImmediate();
      assert.equal(page.get("#retry").hidden, false, "offer recovery before the bindings return");
      assert.equal(page.count("release"), 0);
      page.resume();
      await setImmediate();
      assert.equal(page.count("init"), phase === "init" ? 1 : 0);
      assert.equal(page.count("start"), 0);
      assert.equal(page.count("commit"), 0);
      assert.equal(page.count("release"), 1);
      assert.equal(page.get("#retry").hidden, false);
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
}
