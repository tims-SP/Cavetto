// Compile one application once. Two independent VMs must retain different state.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import path from "node:path";
import { build } from "esbuild";
import { solidPlugin } from "./app-build.mjs";

test("simultaneous Settings instances isolate actions and provider values", async () => {
  const bundle = await build({
    entryPoints: ["apps/settings-redux/main.tsx"], write: false, bundle: true,
    platform: "neutral", format: "iife", conditions: ["development", "browser", "module", "default"],
    define: { "process.env.NODE_ENV": '"development"' },
    plugins: [solidPlugin(false, path.resolve("renderers/solid.js"))],
  });
  const script = new vm.Script(bundle.outputFiles[0].text);
  function instance() {
    const context = vm.createContext({console, setTimeout, clearTimeout, queueMicrotask,
      performance, TextEncoder, Uint8Array, ArrayBuffer, process: {env: {NODE_ENV: "development"}},
      cavettoEmit() {}});
    context.self = context;
    script.runInContext(context, {timeout: 10000});
    context.__cavettoTick();
    return {
      retries: () => JSON.parse(context.__cavettoReadProviders("settings.redux.runtime")).values.retries,
      increment() {
        assert.equal(context.__cavettoDispatchEvent({publicId:"retries-inc-btn", eventType:"click"}), true);
        context.__cavettoTick();
      },
    };
  }
  const a = instance(), b = instance();
  const initial = a.retries();
  assert.equal(initial, b.retries());
  a.increment();
  assert.deepEqual([a.retries(), b.retries()], [initial + 1, initial]);
  b.increment();
  assert.deepEqual([a.retries(), b.retries()], [initial + 1, initial + 1]);
});
