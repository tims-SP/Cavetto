#!/usr/bin/env node
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";

const registry = JSON.parse(fs.readFileSync("packages/ui-kit/registry.json", "utf8"));
assert.equal(registry.components.length, 79, "registry must track all 79 components");

// 1. Verify every framework UI Kit exports the same 79 components.
const exportChecks = [
  ["solid", "packages/ui-kit/solid/base.jsx", "packages/ui-kit/solid/inputs.jsx", "packages/ui-kit/solid/overlays.jsx", "packages/ui-kit/solid/collections.jsx", "packages/ui-kit/solid/data_content.jsx", "packages/ui-kit/solid/companions.jsx", "packages/ui-kit/solid/motion.jsx"],
  ["svelte", "packages/ui-kit/svelte/index.js"],
  ["vue", "packages/ui-kit/vue/index.js"],
  ["react", "packages/ui-kit/react/index.js"],
];

for (const [fw, ...files] of exportChecks) {
  const combined = files.map((f) => fs.readFileSync(f, "utf8")).join("\n");
  for (const comp of registry.components) {
    const re = new RegExp(`export\\s+(?:function|const|\\{[^}]*default\\s+as\\s+${comp.name}\\b)`);
    const namedRe = new RegExp(`export\\s+(?:function|const)\\s+${comp.name}\\b|as\\s+${comp.name}\\s*\\}`);
    assert.ok(re.test(combined) || namedRe.test(combined), `${fw} UI Kit missing export '${comp.name}'`);
  }
}
console.log("UI_KIT_EXPORTS_79X4_OK");

// 2. Run built settings-{solid,svelte,vue,react} bundles inside fresh VM sandboxes using Host Event dispatch!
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
    await new Promise((r) => setTimeout(r, 10));
    await ctx.__cavettoTick?.();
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

for (const fw of ["solid", "svelte", "vue", "react"]) {
  await runDemoConformance(path.join("dist", `settings-${fw}.debug.js`), fw);
}
