// VM-only regression harness. Native layout, keyboard routing and paint require the real hosts.
import assert from "node:assert/strict";
import vm from "node:vm";
import { build } from "esbuild";
import { buildDefines, solidPlugin } from "../app-build.mjs";

const { outputFiles: [bundle] } = await build({
  stdin: {
    contents: [
      'import { mount } from "./packages/cavetto-sdk/src/index.ts";',
      'import { createSignal } from "solid-js";',
      'import { createComponent, createElement, mergeProps, setProp } from "./renderers/solid.ts";',
      'import { getRoot } from "./shared/scene.js";',
      'import * as kit from "./packages/ui-kit/solid/index.js";',
      'Object.assign(globalThis, { scene: getRoot, createElement, setProp });',
      'mount(() => {',
      '  const [props, setProps] = createSignal(globalThis.props);',
      '  globalThis.updateProps = patch => setProps(current => ({ ...current, ...patch }));',
      '  return createComponent(kit[globalThis.control], mergeProps(props));',
      '});',
    ].join("\n"),
    resolveDir: process.cwd(),
  },
  bundle: true, write: false, format: "iife", platform: "browser",
  conditions: ["browser", "module"], plugins: [solidPlugin(true)],
  define: buildDefines(true),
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
  function dispatchEvents(payload) {
    const accepted = ctx.__cavettoDispatchEvent(payload);
    ctx.__cavettoTick();
    return accepted;
  }
  function dispatch(id, eventType, detail = {}) {
    assert(node(id), id);
    return dispatchEvents({ ...detail, publicId: id, eventType });
  }
  const click = id => dispatch(id, "click");
  function update(patch) {
    ctx.updateProps(patch);
    ctx.__cavettoTick();
  }
  return { node, click, dispatch, update, dispatchEvents, queueUpdate: ctx.updateProps,
    createElement: ctx.createElement, setProp: ctx.setProp };
}
