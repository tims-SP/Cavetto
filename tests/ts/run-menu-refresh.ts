// Verify Scene identity and the latest action. Use the same bundle in Rune
// for keyboard navigation, focus rings and focus return (see menu-refresh.tsx).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { buildApplication } from "../../tools/app-build.mjs";

const output = "dist/menu-refresh.debug.js";
await buildApplication({
  entry: "tests/ts/menu-refresh.tsx", output, artifactId: "menu-refresh",
  framework: "uikit", profile: "debug",
});
let move: number | undefined;
const changes: string[] = [];
const app = vm.createContext({
  console, performance, queueMicrotask, setTimeout, clearTimeout, TextEncoder,
  cavettoEmit(batch: string) {
    for (const [op, id, key, value] of JSON.parse(batch)) {
      if (op === "attr" && key === "id" && value === "Move") move = id;
      if (op === "text") changes.push(key);
    }
  },
});
vm.runInContext(readFileSync(output, "utf8"), app);
app.__cavettoTick();
function step(publicId: string, eventType: string) {
  changes.length = 0;
  assert.equal(app.__cavettoDispatchEvent({ publicId, eventType }), true);
  app.__cavettoTick();
}
step("actions", "click");
const focused = move;
assert.ok(focused);
step("refresh", "blur");
assert.equal(move, focused, "Refreshing the same command must not replace its node");
assert.ok(changes.includes("Move 1"));
step("Move", "click");
assert.deepEqual(changes, ["Move 1"]);
console.log("UI_KIT_MENU_REFRESH_OK");
