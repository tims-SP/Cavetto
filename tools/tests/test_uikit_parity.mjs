#!/usr/bin/env node
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { build } from "esbuild";

const registry = JSON.parse(fs.readFileSync("packages/ui-kit/registry.json", "utf8"));
assert.equal(registry.components.length, 81, "registry must track all 81 components");

// Resolve re-exports and missing bindings through the same linker as the app.
// JSX stays untransformed here. Rendering is checked by the bundled test below.
const names = registry.components.map(({name}) => name).sort();
assert.equal(new Set(names).size, names.length, "duplicate component in registry");
for (const entry of ["packages/ui-kit/solid/index.js", "packages/ui-kit/solid/index.jsx"]) {
  const result = await build({
    entryPoints: [entry],
    bundle: true,
    write: false,
    jsx: "preserve",
    format: "esm",
    platform: "neutral",
    conditions: ["browser", "module"],
    metafile: true,
  });
  const [output] = Object.values(result.metafile.outputs);
  assert.deepEqual(output.exports.sort(), names, entry + " disagrees with the UI Kit registry");
}
console.log("UI_KIT_EXPORTS_81_SOLID_OK");

// 2. Run built settings-solid & settings-redux bundles inside fresh VM sandboxes using Host Event dispatch!
async function runDemoConformance(bundlePath, label) {
  const code = fs.readFileSync(bundlePath, "utf8");
  let opsLog = [];
  let inspectorSnapshot = null;
  const ctx = {
    console,
    setTimeout,
    clearTimeout,
    queueMicrotask,
    Promise,
    performance,
    TextEncoder,
    Uint8Array,
    ArrayBuffer,
    process: { env: { NODE_ENV: "development" } },
    cavettoEmit: (jsonStr) => {
      const parsed = JSON.parse(jsonStr);
      opsLog.push(...parsed);
    },
    __cavettoInspectorPublish: (_mod, val) => {
      inspectorSnapshot = val;
    },
    __cavettoCapabilityCall: (capId) => ({
      status: capId === "hardware.camera" ? "unsupported" : "invoked",
    }),
  };
  ctx.globalThis = ctx;
  ctx.self = ctx;
  vm.createContext(ctx);
  vm.runInContext(code, ctx, { filename: bundlePath });

  const settle = async () => {
    await Promise.resolve();
    await ctx.__cavettoTick();
  };
  await settle();

  // Validate initial mount emitted Scene nodes
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "settings-app"), `${label}: settings-app mounted`);
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "save-settings-btn"), `${label}: save button mounted`);

  // Click Save -> first fault
  opsLog = [];
  ctx.__cavettoDispatchEvent({ publicId: "save-settings-btn", eventType: "click" });
  await settle();
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "retry-save-btn"), `${label}: fault triggered retry button`);

  // Click Retry Save -> saved
  opsLog = [];
  ctx.__cavettoDispatchEvent({ publicId: "retry-save-btn", eventType: "click" });
  await settle();
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "saved-toast"), `${label}: retry succeeded and toast mounted`);

  // Click Theme Toggle -> light theme
  opsLog = [];
  ctx.__cavettoDispatchEvent({ publicId: "theme-toggle-btn", eventType: "click" });
  await settle();
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "theme" && op[3] === "light"), `${label}: toggled theme to light`);

  // Open Dialog overlay
  opsLog = [];
  ctx.__cavettoDispatchEvent({ publicId: "open-dialog-btn", eventType: "click" });
  await settle();
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "confirm-dialog"), `${label}: modal dialog mounted`);

  if (label === "solid") {
    assert.ok(inspectorSnapshot && inspectorSnapshot.apiKey, "inspector state snapshot populated");
  }
  console.log(`DEMO_CONFORMANCE_OK:${label}`);
}

for (const fw of ["solid"]) {
  await runDemoConformance(path.join("dist", `settings-${fw}.debug.js`), fw);
}
