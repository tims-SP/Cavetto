// Real Solid components and Scene commits in the VM. Native key routing is
// tested in input/command.rs; OS input and painting require Linux Host acceptance.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { buildApplication } from "../../tools/app-build.mjs";

const output = "dist/command-keys.debug.js";
await buildApplication({ entry: "tests/ts/command-keys.tsx", output,
  artifactId: "command-keys", framework: "uikit", profile: "debug" });
function observe(output: string) {
  const nodes = new Map<number, { name: string; attrs: Record<string, unknown>; text: string }>();
  // Observe the component through the existing Mutation output.
  const parents = new Map<number, number>();
  let root: number | undefined;
  const observed = vm.createContext({ console, performance, queueMicrotask, setTimeout, clearTimeout, TextEncoder,
    cavettoEmit(batch: string) {
      for (const [op, id, key, value] of JSON.parse(batch)) {
        if (op === "create") {
          if (root === undefined) root = id;
          nodes.set(id, { name: value, attrs: {}, text: "" });
        }
        if (op === "attr") nodes.get(id)!.attrs[key] = value;
        if (op === "text") nodes.get(id)!.text = key;
        if (op === "insert") parents.set(key, id);
        if (op === "remove") parents.delete(key);
      }
    },
  });
  vm.runInContext(readFileSync(output, "utf8"), observed);
  observed.__cavettoTick();
  function visible() {
    return [...nodes].filter(([id]) => {
      while (parents.has(id)) id = parents.get(id)!;
      return id === root;
    }).map(([, node]) => node);
  }
  function byId(id: string) { return visible().find(n => n.attrs.id === id); }
  function step(id: string, eventType: string, detail: Record<string, unknown> = {}) {
    assert.equal(observed.__cavettoDispatchEvent({ publicId: id, eventType, ...detail }), true);
    observed.__cavettoTick();
  }
  function active() { return visible().filter(n => n.attrs.role === "option" && n.attrs.selected).map(n => n.attrs.name); }
  return { byId, step, active, visible };
}
const { byId, step, active, visible } = observe(output);
function key(key: string) { step("commands-input", "command", { key }); }
step("command-trigger", "click");
assert.equal(byId("commands-input")!.attrs["data-command-input"], true);
assert.equal(byId("commands-input")!.attrs.autoFocus, true);
assert.equal(byId("command-panel")!.attrs.anchorRef, "command-trigger");
assert.equal(byId("ordinary-input")!.attrs["data-command-input"], undefined);
assert.deepEqual(active(), ["Alpha"]);
key("down"); assert.deepEqual(active(), ["Beta"]);
key("up"); assert.deepEqual(active(), ["Alpha"]);
key("up"); assert.deepEqual(active(), ["Bravo"]);
step("commands-input", "input", { value: "BE" });
assert.deepEqual(active(), ["Beta"]);
key("enter");
assert.equal(byId("commands-input"), undefined);
assert.ok(visible().some(n => n.text === "Beta"));
step("command-trigger", "click");
assert.equal(byId("commands-input")!.attrs.value, "");
assert.deepEqual(active(), ["Alpha"]);
step("commands-input", "input", { text: "missing" });
assert.deepEqual(active(), []);
key("down"); key("up"); key("enter");
assert.ok(byId("commands-input"), "Empty Enter must leave the panel open");
key("escape"); assert.equal(byId("commands-input"), undefined);
step("command-trigger", "click");
assert.deepEqual(active(), ["Alpha"]);
step("commands-input", "input", { value: "br" });
assert.deepEqual(active(), ["Bravo"]);
key("enter");
assert.ok(visible().some(n => n.text === "Bravo"));
console.log("COMMAND_COMPONENT_KEYS_OK");
const showcase = "dist/uikit-showcase.debug.js";
await buildApplication({ entry: "apps/uikit-showcase/main.tsx", output: showcase,
  artifactId: "uikit-showcase:debug", framework: "uikit", profile: "debug" });
const official = observe(showcase);
official.step("tab-collections-btn", "click");
official.step("showcase-command-trigger", "click");
assert.equal(official.byId("showcase-command-panel")!.attrs.anchorRef, "showcase-command-trigger");
official.step("showcase-command-input", "command", { key: "down" });
assert.deepEqual(official.active(), ["Show Beta"]);
official.step("showcase-command-input", "input", { value: "beta" });
official.step("showcase-command-input", "command", { key: "enter" });
assert.equal(official.byId("showcase-tabs-b")!.attrs.selected, true);
assert.equal(official.byId("showcase-command-input"), undefined);
official.step("showcase-command-trigger", "click");
assert.equal(official.byId("showcase-command-input")!.attrs.value, "");
official.step("showcase-command-input", "command", { key: "escape" });
assert.equal(official.byId("showcase-command-input"), undefined);
console.log("COMMAND_OFFICIAL_ENTRY_OK");
