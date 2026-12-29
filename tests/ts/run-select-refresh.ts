// Scene identity regression. Test the keyboard and focus ring in Rune with
// the same bundle, following the steps in select-refresh.tsx.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { buildApplication } from "../../tools/app-build.mjs";

const output = "dist/select-refresh.debug.js";
await buildApplication({
  entry: "tests/ts/select-refresh.tsx", output, artifactId: "select-refresh",
  framework: "uikit", profile: "debug",
});
const ids = new Map<string, number>();
const changes: string[] = [];
const app = vm.createContext({
  console, performance, queueMicrotask, setTimeout, clearTimeout, TextEncoder,
  cavettoEmit(batch: string) {
    for (const [op, id, key, value] of JSON.parse(batch)) {
      if (op === "attr" && key === "id") ids.set(value, id);
      if (op === "text") changes.push(key);
    }
  },
});
vm.runInContext(readFileSync(output, "utf8"), app);
app.__cavettoTick();
function dispatch(event: Record<string, unknown>) {
  changes.length = 0;
  assert.equal(app.__cavettoDispatchEvent(event), true);
  app.__cavettoTick();
}
dispatch({ publicId: "choice-trigger", eventType: "click" });
const option = ids.get("choice-option-C");
assert.ok(option);
dispatch({ publicId: "panel", eventType: "focus", phase: "bubble", originNodeId: option });
assert.equal(ids.get("choice-option-C"), option, "Same value must keep its focused button");
assert.ok(changes.includes("Updated C"));
assert.ok(changes.includes("✓ Updated B"));
dispatch({ targetNodeId: option, eventType: "click" });
assert.ok(changes.includes("Selection C / commits 1"));
console.log("UI_KIT_SELECT_REFRESH_OK");
