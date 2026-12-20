// VM-only regression harness. Native layout, keyboard routing and paint require the real hosts.
import assert from "node:assert/strict";
import vm from "node:vm";
import { build } from "esbuild";
import { solidPlugin } from "../app-build.mjs";

const { outputFiles: [bundle] } = await build({
  stdin: {
    contents: [
      'import { mount } from "./packages/cavetto-sdk/src/index.ts";',
      'import { createComponent, createElement, setProp } from "./renderers/solid.ts";',
      'import { getRoot } from "./shared/scene.js";',
      'import * as kit from "./packages/ui-kit/solid/index.js";',
      'Object.assign(globalThis, { scene: getRoot, createElement, setProp });',
      'mount(() => createComponent(kit[globalThis.control], globalThis.props));',
    ].join("\n"),
    resolveDir: process.cwd(),
  },
  bundle: true, write: false, format: "iife", platform: "browser",
  conditions: ["browser", "module"], plugins: [solidPlugin(true)],
  define: { "process.env.NODE_ENV": '"production"' },
});
const script = new vm.Script(bundle.text);

export function render(control, props, Clock = Date) {
  const ctx = vm.createContext({
    console, performance, queueMicrotask, setTimeout, clearTimeout,
    control, props, Date: Clock,
  });
  script.runInContext(ctx);
  ctx.__cavettoTick();
  function node(id) {
    const queue = [ctx.scene()];
    while (queue.length) {
      const current = queue.pop();
      if (current.attrs?.id === id) return current;
      queue.push(...current.children);
    }
  }
  function dispatch(id, eventType, detail = {}) {
    assert(node(id), id);
    const accepted = ctx.__cavettoDispatchEvent({ ...detail, publicId: id, eventType });
    ctx.__cavettoTick();
    return accepted;
  }
  const click = id => dispatch(id, "click");
  return { node, click, dispatch, createElement: ctx.createElement, setProp: ctx.setProp };
}
