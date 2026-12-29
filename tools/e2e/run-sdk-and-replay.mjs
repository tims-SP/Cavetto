#!/usr/bin/env node
/** Supervise private Settings processes. A reload is not a process restart. */
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import { CavettoTestSdkClient } from "../../packages/cavetto-test-sdk/index.mjs";

const appBin = process.argv[2] || "target/debug/cavetto-dev-host";
const bundle = process.argv[3] || "dist/settings-solid.debug.js";
const scenario = {
  scenario_id: "node-sdk-20x-replay",
  scenario_version: "0.1.0",
  description: "Navigate and save after restarting Settings",
  lifecycle_policy: "restart_app",
  steps: [{ action: "navigate", target_id: "main-tabs-data" }],
  assertions: [{ assertion_id: "chart", target_id: "chart-card", kind: "element_exists", expected: true }],
};

async function withHost(dataDir, run) {
  const token = randomBytes(32).toString("hex");
  const env = { ...process.env, CAVETTO_DEV_RUNTIME_TOKEN: token,
    DISPLAY: process.env.DISPLAY || ":99", LIBGL_ALWAYS_SOFTWARE: "1" };
  delete env.CAVETTO_DEV_OBSERVER_TOKEN;
  delete env.CAVETTO_DEV_RUNTIME_ENDPOINT;
  const child = spawn(appBin, ["--bundle", bundle, "--framework", "solid", "--profile", "debug",
    "--listen", "127.0.0.1:0", "--data-dir", dataDir], { env, stdio: ["ignore", "pipe", "inherit"] });
  const lines = createInterface({ input: child.stdout });
  const prefix = "CAVETTO_DEV_HOST_READY:";
  let timer;
  try {
    const ready = await new Promise((resolve, reject) => {
      timer = setTimeout(() => reject(new Error("Host startup timeout")), 25000);
      child.once("error", reject);
      child.once("exit", () => reject(new Error("Host exited before ready")));
      lines.on("line", line => {
        if (line.startsWith(prefix)) resolve(line.slice(prefix.length));
      });
    });
    clearTimeout(timer);
    const descriptor = JSON.parse(ready);
    assert.equal(descriptor.pid, child.pid);
    const sdk = new CavettoTestSdkClient({ endpoint: descriptor.endpoint, token, principalId: "node-sdk-runner" });
    const epoch = await sdk.acquireController();
    const status = await sdk.status();
    assert.equal(status.ok, true);
    const session = status.data.session;
    assert.ok(epoch >= 1 && session.lease_epoch === epoch && session.controller_principal);
    assert.ok(session.runtime_process_instance_id && session.session_id);
    assert.equal(session.runtime_process_instance_id, descriptor.runtime_process_instance_id);
    assert.equal(session.session_id, descriptor.session_id);
    await sdk.waitForId("settings-card");
    const identity = { pid: child.pid, sessionId: session.session_id, processInstanceId: session.runtime_process_instance_id };
    await run(sdk, identity);
    return identity;
  } finally {
    clearTimeout(timer);
    lines.close();
    if (child.pid && child.exitCode === null && child.signalCode === null) {
      const exited = once(child, "exit");
      child.kill();
      const force = setTimeout(() => child.kill("SIGKILL"), 3000);
      try { await exited; } finally { clearTimeout(force); }
    }
  }
}

const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), "cavetto-sdk-e2e-"));
try {
  let previous = await withHost(dataDir, async (sdk, identity) => {
    const same = await sdk.call("scenario.run", { scenario, restartFrom: identity });
    assert.equal(same.error?.code, "UNSUPPORTED_CAPABILITY");
    const missing = await sdk.call("test_control.route.navigate", { routeId: "missing-tab" });
    assert.equal(missing.error?.code, "UNSUPPORTED_CAPABILITY");
    await sdk.waitForId("settings-card");
  });
  let eventsRecorded = 0;
  for (let i = 0; i < 20; ++i) {
    previous = await withHost(dataDir, async (sdk, current) => {
      assert.notEqual(current.pid, previous.pid);
      assert.notEqual(current.sessionId, previous.sessionId);
      assert.notEqual(current.processInstanceId, previous.processInstanceId);
      const result = await sdk.call("scenario.run", { scenario, restartFrom: previous });
      assert.equal(result.data?.outcome, "passed", "restart/navigation failed on run " + i);
      await sdk.waitForId("chart-card");
      await sdk.waitForId("settings-card", 8000, "absent");
      const back = await sdk.call("test_control.route.navigate", { routeId: "main-tabs-settings", mode: "user_navigation" });
      assert.equal(back.ok, true);
      await sdk.waitForId("settings-card");
      await sdk.waitForId("chart-card", 8000, "absent");
      const saved = await sdk.runScenario({
        ...scenario, scenario_id: "save-after-navigation", lifecycle_policy: "reuse_session",
        steps: [{ action: "click", target_id: "save-settings-btn" }, { action: "click", target_id: "retry-save-btn" }],
        assertions: [{ assertion_id: "toast-ok", target_id: "saved-toast", kind: "element_exists", expected: true }],
      });
      assert.equal(saved.data?.outcome, "passed", "save failed on run " + i);
      const trace = await sdk.trace({ sessionId: current.sessionId, eventName: "scenario.run.terminal" });
      assert.equal(trace.data?.events.length, 2);
      eventsRecorded += trace.data.events.length;
    });
  }
  console.log(JSON.stringify({ ok: true, replays: 20, eventsRecorded }));
} finally {
  fs.rmSync(dataDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 150 });
}
