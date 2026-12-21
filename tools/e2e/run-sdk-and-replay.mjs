#!/usr/bin/env node
/**
 * Live Integration Test for:
 * - Node/TS Test SDK (`packages/cavetto-test-sdk/index.mjs`) over /runtime/v1/rpc
 * - 20x Scenario IR determinism replay (`D6`)
 * - Diagnostic bundle & trace catalog verification
 */
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { spawn } from "node:child_process";
import { CavettoTestSdkClient } from "../../packages/cavetto-test-sdk/index.mjs";

const appBin = process.argv[2] || "target/debug/cavetto-dev-host";
const bundle = process.argv[3] || "dist/settings-solid.debug.js";
const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), "cavetto-sdk-e2e-"));

const token = randomBytes(32).toString("hex");
const hostEnv = { ...process.env, CAVETTO_DEV_RUNTIME_TOKEN: token };
delete hostEnv.CAVETTO_DEV_OBSERVER_TOKEN;
delete hostEnv.CAVETTO_DEV_RUNTIME_ENDPOINT;
const appProc = spawn(
  appBin,
  ["--bundle", bundle, "--framework", "solid", "--profile", "debug", "--listen", "127.0.0.1:0", "--data-dir", dataDir],
  {
    env: { ...hostEnv, DISPLAY: process.env.DISPLAY || ":99", LIBGL_ALWAYS_SOFTWARE: "1" },
    stdio: ["ignore", "pipe", "pipe"],
  }
);

let ready = null;
const readyPromise = new Promise((resolve, reject) => {
  let buf = "";
  const timer = setTimeout(() => reject(new Error("Timed out waiting for cavetto-dev-host ready")), 25000);
  appProc.stdout.on("data", (chunk) => {
    buf += chunk.toString();
    for (const line of buf.split("\n")) {
      if (line.startsWith("CAVETTO_DEV_HOST_READY:")) {
        clearTimeout(timer);
        resolve(JSON.parse(line.slice("CAVETTO_DEV_HOST_READY:".length)));
        return;
      }
    }
  });
  appProc.on("exit", (code) => {
    clearTimeout(timer);
    reject(new Error(`cavetto-dev-host exited early (${code})`));
  });
});

try {
  ready = await readyPromise;
  const sdk = new CavettoTestSdkClient({ endpoint: ready.endpoint, token, principalId: "node-sdk-runner" });
  const epoch = await sdk.acquireController();
  assert.ok(epoch >= 1);

  const obs = await sdk.observe();
  assert.equal(obs.ok, true);
  assert.ok(obs.data.nodeCount > 5);

  const sc = {
    scenario_id: "node-sdk-20x-replay",
    scenario_version: "0.1.0",
    description: "20x independent replay over Node Test SDK",
    lifecycle_policy: "reset_fixture",
    steps: [
      { action: "click", target_id: "save-settings-btn" },
      { action: "click", target_id: "retry-save-btn" },
    ],
    assertions: [{ assertion_id: "toast-ok", target_id: "saved-toast", kind: "element_exists", expected: true }],
  };

  for (let i = 0; i < 20; i++) {
    // Hot reload back to clean gen before every scenario step, or reset fault state cleanly via hot reload!
    if (i > 0) {
      const rel = await sdk.reloadApp();
      assert.equal(rel.ok, true);
    }
    const r = await sdk.runScenario(sc);
    assert.equal(r.ok, true, `run ${i} failed: ${JSON.stringify(r)}`);
    assert.equal(r.data.outcome, "passed", `run ${i} outcome != passed`);
  }

  const tr = await sdk.trace();
  assert.equal(tr.ok, true);
  assert.ok(tr.data.events.length >= 20);

  console.log(JSON.stringify({ ok: true, endpoint: ready.endpoint, replays: 20, eventsRecorded: tr.data.events.length }));
} finally {
  if (!appProc.killed && appProc.exitCode === null) {
    if (process.platform === "win32") {
      appProc.kill();
    } else {
      appProc.kill("SIGTERM");
    }
    await Promise.race([
      new Promise((resolve) => appProc.once("exit", resolve)),
      new Promise((resolve) => setTimeout(resolve, 3000)),
    ]);
  }
  try {
    fs.rmSync(dataDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 150 });
  } catch {
    // Best-effort temp dir cleanup on Windows file locks
  }
}
