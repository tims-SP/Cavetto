// Spec: docs/specs/node-compat.md
// Run as an ordinary Node entry and as a packaged Cavetto app/worker pair.
"use strict";
const assert=require("assert").strict;
const {once}=require("events");
const {Worker,parentPort,isMainThread,resourceLimits}=require("worker_threads");

function snapshot(value) {
  return JSON.stringify({stackSizeMb:value.stackSizeMb});
}

if(!isMainThread) {
  const inside = snapshot(resourceLimits);
  parentPort.postMessage({kind:"limits",inside});
  parentPort.on("message", message => {
    if(message === "done") {
      parentPort.close();
      process.exit(0);
    }
  });
} else {
  async function run() {
    // Node ignores non-object resourceLimits values and non-numeric
    // stackSizeMb entries; the worker still starts with the default 4 MiB.
    const ignored = [undefined, null, 42, "foo", [], {}, {stackSizeMb: "abc"}];
    const ignoredInside = [];
    for (const value of ignored) {
      const worker = new Worker(__filename, {resourceLimits: value});
      const exit = once(worker, "exit");
      const [msg] = await once(worker, "message");
      assert.equal(msg.kind, "limits");
      assert.equal(msg.inside, JSON.stringify({stackSizeMb: 4}));
      assert.equal(snapshot(worker.resourceLimits), JSON.stringify({stackSizeMb: 4}));
      worker.postMessage("done");
      assert.deepEqual(await exit, [0]);
      assert.equal(snapshot(worker.resourceLimits), "{}");
      ignoredInside.push(msg.inside);
    }

    // Default worker: 4 MiB stack, visible on both sides while running.
    const defaults = new Worker(__filename);
    const defaultExit = once(defaults, "exit");
    const [defaultMsg] = await once(defaults, "message");
    assert.equal(defaultMsg.kind, "limits");
    assert.equal(defaultMsg.inside, JSON.stringify({stackSizeMb: 4}));
    assert.equal(snapshot(defaults.resourceLimits), JSON.stringify({stackSizeMb: 4}));
    // Fresh snapshots: mutating the returned object must not affect the getter.
    const first = defaults.resourceLimits;
    first.stackSizeMb = 99;
    assert.equal(snapshot(defaults.resourceLimits), JSON.stringify({stackSizeMb: 4}));
    defaults.postMessage("done");
    assert.deepEqual(await defaultExit, [0]);
    assert.equal(snapshot(defaults.resourceLimits), "{}");

    // Explicit 6 MiB stack flows to the child and is visible on both sides.
    const six = new Worker(__filename, {resourceLimits: {stackSizeMb: 6}});
    const sixExit = once(six, "exit");
    const [sixMsg] = await once(six, "message");
    assert.equal(sixMsg.kind, "limits");
    assert.equal(sixMsg.inside, JSON.stringify({stackSizeMb: 6}));
    assert.equal(snapshot(six.resourceLimits), JSON.stringify({stackSizeMb: 6}));
    const parentSnap = six.resourceLimits;
    parentSnap.stackSizeMb = 1;
    assert.equal(snapshot(six.resourceLimits), JSON.stringify({stackSizeMb: 6}));
    six.postMessage("done");
    assert.deepEqual(await sixExit, [0]);
    assert.equal(snapshot(six.resourceLimits), "{}");

    return {
      status: "PASS",
      ignoredInside,
      defaultInside: defaultMsg.inside,
      sixInside: sixMsg.inside,
      defaultAfterExit: snapshot(defaults.resourceLimits),
      sixAfterExit: snapshot(six.resourceLimits),
    };
  }
  function finish(result) {
    const text = JSON.stringify(result);
    if (typeof cavettoEmit === "function") cavettoEmit(JSON.stringify([["create", 1, "fragment", "", ""], ["create", 2, "text", "", text], ["insert", 1, 2, null]]));
    else console.log("result=" + text);
  }
  run().then(finish, error => { finish({status: "FAIL", error: String(error), stack: error.stack}); process.exit(1); });
}
