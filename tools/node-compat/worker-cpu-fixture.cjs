// Spec: docs/specs/node-compat.md
// Run as an ordinary Node entry and as a packaged Cavetto app/worker pair.
"use strict";
const assert=require("assert").strict;
const {once}=require("events");
const {Worker,parentPort,isMainThread}=require("worker_threads");

function validate(result) {
  assert.ok(typeof result === "object" && result !== null);
  assert.ok(Number.isFinite(result.user));
  assert.ok(Number.isFinite(result.system));
  assert.ok(result.user >= 0);
  assert.ok(result.system >= 0);
}

function checkInvalid(worker) {
  // Node treats falsy prev values as absent; only truthy invalid values throw.
  for (const value of [NaN, undefined, null, false, 0, ""]) {
    worker.cpuUsage(value);
  }
  for (const value of [-1, 1.1, {}, [], function() {}, Symbol(), true, Infinity,
    {user: -1, system: 1}, {user: 1, system: -1}, {user: 1}, {system: 1},
    {user: "1", system: 1}, {user: 1, system: "1"}]) {
    assert.throws(() => { worker.cpuUsage(value); }, error => {
      assert.ok(error instanceof Error);
      assert.ok(error.code === "ERR_OUT_OF_RANGE" || error.code === "ERR_INVALID_ARG_TYPE",
        "unexpected error code: " + String(error.code));
      // Node renders coded errors as "TypeError [ERR_CODE]: message"; the
      // upstream harness matches that text, so assert both forms here.
      const text = String(error);
      assert.ok(text.includes(error.code), "String(error) must include the code: " + text);
      assert.ok(text.startsWith(error.name + " [" + error.code + "]: "),
        "String(error) must use Node's coded error format: " + text);
      assert.ok(text.includes(error.message), "String(error) must include the message: " + text);
      return true;
    });
  }
}

if (!isMainThread) {
  parentPort.on("message", message => {
    if (message === "burn") {
      // Real CPU work on the worker's own JS thread: dynamic arithmetic that
      // the engine cannot fold away, with a checksum posted back to the parent.
      let checksum = 0;
      for (let i = 1; i <= 4000000; i++) {
        checksum = (checksum + ((i * 2654435761) % 1000003)) % 2147483647;
      }
      parentPort.postMessage({kind: "burned", checksum});
      return;
    }
    if (message === "done") {
      parentPort.close();
      process.exit(0);
    }
  });
} else {
  async function run() {
    const worker = new Worker(__filename);
    const exit = once(worker, "exit");
    await once(worker, "online");
    checkInvalid(worker);
    const prev = await worker.cpuUsage();
    validate(prev);
    // Burn CPU on the worker's own JS thread so the delta is observable.
    const burned = once(worker, "message");
    worker.postMessage("burn");
    const [result] = await burned;
    assert.equal(result.kind, "burned");
    assert.ok(Number.isSafeInteger(result.checksum) && result.checksum > 0);
    const curr = await worker.cpuUsage();
    validate(curr);
    assert.ok(curr.user >= prev.user);
    assert.ok(curr.system >= prev.system);
    assert.ok(curr.user > prev.user, "worker CPU burn must advance user time");
    const delta = await worker.cpuUsage(curr);
    validate(delta);
    assert.ok(delta.user >= 0);
    assert.ok(delta.system >= 0);
    // Concurrent requests must all resolve with valid samples.
    const concurrent = await Promise.all([
      worker.cpuUsage(),
      worker.cpuUsage(prev),
      worker.cpuUsage(curr),
    ]);
    for (const sample of concurrent) validate(sample);
    assert.ok(concurrent[0].user >= curr.user);
    assert.ok(concurrent[1].user >= 0);
    assert.ok(concurrent[2].user >= 0);
    worker.postMessage("done");
    assert.deepEqual(await exit, [0]);
    await assert.rejects(worker.cpuUsage(), {code: "ERR_WORKER_NOT_RUNNING"});
    await assert.rejects(worker.cpuUsage(prev), {code: "ERR_WORKER_NOT_RUNNING"});
    // Normalized witness only: raw user/system values inherently differ.
    return {
      status: "PASS",
      burned: result.kind === "burned" && Number.isSafeInteger(result.checksum) && result.checksum > 0,
      monotonic: curr.user >= prev.user && curr.system >= prev.system,
      increased: curr.user > prev.user,
      deltaNonNegative: delta.user >= 0 && delta.system >= 0,
      concurrentValid: concurrent.every(sample => Number.isFinite(sample.user) && Number.isFinite(sample.system) && sample.user >= 0 && sample.system >= 0),
      exitCode: 0,
    };
  }
  function finish(result) {
    const text = JSON.stringify(result);
    if (typeof cavettoEmit === "function") cavettoEmit(JSON.stringify([["create", 1, "fragment", "", ""], ["create", 2, "text", "", text], ["insert", 1, 2, null]]));
    else console.log("result=" + text);
  }
  run().then(finish, error => { finish({status: "FAIL", error: String(error), stack: error.stack}); process.exit(1); });
}
