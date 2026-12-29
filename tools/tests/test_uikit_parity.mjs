#!/usr/bin/env node
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { build } from "esbuild";
import "./test_uikit_calendar.mjs";
import "./test_uikit_interaction.mjs";
import "./test_uikit_motion.mjs";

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

// WCAG relative luminance for the opaque semantic foreground/background
// pairs. Alpha blending and the actual rendered frame have separate tests.
function luminance(hex) {
  assert.match(hex, /^#[0-9a-f]{6}$/i);
  const linear = offset => {
    const v = Number.parseInt(hex.slice(offset, offset + 2), 16) / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(1) + 0.7152 * linear(3) + 0.0722 * linear(5);
}

function checkContrast(label, foreground, background) {
  const a = luminance(foreground);
  const b = luminance(background);
  const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  assert.ok(ratio >= 4.5, label + " contrast " + ratio.toFixed(2) + " for " + foreground + " on " + background);
}

const tokens = await build({
  entryPoints: ["packages/ui-kit/tokens.js"], bundle: true, write: false, format: "cjs",
});
const bundle = { exports: {} };
vm.runInNewContext(tokens.outputFiles[0].text, { module: bundle });
const { themes, resolveButtonRecipe } = bundle.exports;
for (const [name, theme] of Object.entries(themes)) {
  const check = (text, fill) => checkContrast(name + " " + text + "/" + fill, theme[text], theme[fill]);
  check("foreground", "background");
  check("foreground", "input");
  for (const surface of ["card", "popover", "muted", "warning", "accent"]) check(surface + "Foreground", surface);
  for (const surface of ["background", "card", "popover", "muted"]) {
    check("errorText", surface);
    check("mutedForeground", surface);
  }
  for (const variant of ["default", "secondary", "destructive", "ghost", "outline"]) {
    const button = resolveButtonRecipe({ theme: name, variant });
    const plain = button.background === "transparent" ? theme.popover : button.background;
    checkContrast(name + " " + variant, button.color, plain);
    checkContrast(name + " " + variant + " hover", button.color, button.stateRecipes.hover.background);
  }
}
console.log("UI_KIT_THEME_CONTRAST_OK");

// Run the bundled settings application inside an isolated VM with Host Event dispatch.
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
