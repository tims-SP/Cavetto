// Spec: docs/specs/motion.md
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { build } from "esbuild";
import { buildDefines, solidPlugin } from "../app-build.mjs";

const { outputFiles: [bundle] } = await build({
  entryPoints: ["tests/ts/motion-remount.tsx"],
  bundle: true, write: false, format: "iife", platform: "browser",
  conditions: ["development", "browser", "module", "default"], plugins: [solidPlugin(false)],
  define: buildDefines(false),
});
const script = new vm.Script(bundle.text);

function mount() {
  const ops = [];
  const context = vm.createContext({
    console, performance, queueMicrotask, setTimeout, clearTimeout,
    cavettoEmit(batch) { ops.push(...JSON.parse(batch)); },
  });
  script.runInContext(context);
  context.__cavettoTick();
  function click(publicId) {
    ops.length = 0;
    assert.equal(context.__cavettoDispatchEvent({ publicId, eventType: "click" }), true, publicId);
    context.__cavettoTick();
  }
  function node(name) {
    return ops.find(([op,, attr, value]) => op === "attr" && attr === "id" && value === name)?.[1];
  }
  function motion(kind) {
    return ops.filter(([op,, command]) => op === "motion" && command.op === kind);
  }
  const owners = () => JSON.parse(context.__cavettoReadDevOwnership());
  const cachedNodes = new Set(["cache", "panel", "track", "detail"].map(node));
  function remount(...changes) {
    const mounted = owners();
    const hidden = mounted.filter(owner => !owner.node_ids.some(id => cachedNodes.has(id)));
    assert.ok(hidden.length < mounted.length);
    click("toggle");
    assert.ok(ops.some(([op,, child]) => op === "remove" && child === cache));
    assert.deepEqual(owners(), hidden, "cached controls must leave the live source map");
    for (const change of changes) {
      if (change === undefined) continue;
      click(change);
      assert.ok(!ops.some(([op]) => op === "motion"));
      assert.deepEqual(owners(), hidden, "hidden edits cannot republish owners");
    }
    click("toggle");
    assert.equal(node("cache"), cache);
    assert.deepEqual(owners(), mounted, "remount restores the same source owners and locations");
  }
  const cache = node("cache");
  assert.ok(cache);
  return { click, node, motion, remount, ops };
}

test("renaming a Solid motion group updates its registered owner and cached declaration", () => {
  const { click, node, motion, remount } = mount();
  const panel = node("panel");
  const groups = () => motion("register_group").map(([, id, cmd]) => [id, cmd.group.group_id]);
  assert.deepEqual(groups(), [[panel, "first"]]);
  click("rename");
  assert.deepEqual(groups(), [[panel, "second"]]);
  assert.deepEqual(motion("shared_transition"), []);
  assert.deepEqual(motion("submit_track").map(([, , cmd]) => cmd.track.group_id), ["second"]);
  remount();
  assert.deepEqual(groups(), [[panel, "second"]]);
  remount("rename");
  assert.deepEqual(groups(), [[panel, "first"]]);
});

test("a cached SharedElement respects opt-out and remains an explicit endpoint", () => {
  const { click, node, motion, remount } = mount();
  const detail = node("detail");
  const pairs = () => motion("shared_transition").map(([, , cmd]) =>
    [cmd.source_element_id, cmd.target_element_id]);
  assert.deepEqual(pairs(), [["thumb", "detail"]]);
  click("auto");
  assert.deepEqual(pairs(), []);
  assert.deepEqual(motion("evict_element"), []);
  remount();
  assert.equal(node("detail"), detail);
  assert.deepEqual(motion("register_identity").map(([, id, cmd]) =>
    [id, cmd.identity.element_id, cmd.identity.shared_id]), [[detail, "detail", "photo"]]);
  assert.deepEqual(pairs(), []);
  remount("auto");
  assert.deepEqual(pairs(), [["thumb", "detail"]]);
  remount("auto");
  assert.deepEqual(pairs(), []);
});

test("hidden edits publish only the last shared endpoint declaration on each remount", () => {
  const { node, motion, remount } = mount();
  const detail = node("detail");
  assert.ok(detail);
  for (const [changes, automatic] of [
    [["auto", "rename", "fade"], false],
    [[], false],
    [["auto", "fade", "auto"], false],
    [["rename", "auto"], true],
    [[], true],
  ]) {
    remount(...changes);
    assert.equal(node("detail"), detail);
    assert.deepEqual(motion("register_identity").map(([, id, { identity }]) =>
      [id, identity.element_id, identity.shared_id]), [[detail, "detail", "photo"]]);
    assert.deepEqual(motion("shared_transition").map(([, id, cmd]) =>
      [id, cmd.shared_id, cmd.source_element_id, cmd.target_element_id]),
      automatic ? [[detail, "photo", "thumb", "detail"]] : []);
    assert.deepEqual(motion("submit_track"), []);
  }
});

test("disposing a Solid owner still evicts its shared endpoint", () => {
  const { click, node, motion } = mount();
  const source = node("source");
  click("dispose");
  assert.deepEqual(motion("evict_element").map(([, id, cmd]) =>
    [id, cmd.element_id, cmd.reason]), [[source, "source", "SharedElement unmounted"]]);
});

test("a cached Animated panel restores current opacity without replaying its track", () => {
  const { click, node, motion, remount, ops } = mount();
  const track = node("track");
  const fades = () => motion("submit_track").map(([, id, { track }]) =>
    [id, track.group_id, track.from.value, track.to.value]);
  assert.deepEqual(fades(), [[track, "first", 0, 1]]);
  for (const [change, expected] of [["fade", 0], ["fade", 0.5], [undefined, 0.5]]) {
    remount(change);
    assert.equal(node("track"), track);
    assert.deepEqual(fades(), []);
    const opacity = ops.filter(([op, id, key]) =>
      op === "attr" && id === track && key === "opacity");
    assert.deepEqual(opacity, [["attr", track, "opacity", expected]]);
  }
  click("fade");
  assert.deepEqual(fades(), [[track, "first", 0.5, 1]]);
});

test("cached remount cycles keep one group owner and stable opacity without replay", () => {
  const { click, node, motion, remount, ops } = mount();
  const panel = node("panel");
  const track = node("track");
  const groups = () => motion("register_group").map(([, id, cmd]) => [id, cmd.group.group_id]);
  const fades = () => motion("submit_track").map(([, id, { track }]) => [id, track.group_id, track.from.value, track.to.value]);
  const opacity = () => ops.filter(([op, id, key]) => op === "attr" && id === track && key === "opacity");
  const next = value => value === 1 ? 0 : value + 0.5;
  let group = "first";
  let value = 1;
  for (let round = 0; round < 256; round++) {
    click("rename");
    group = group === "first" ? "second" : "first";
    assert.deepEqual(groups(), [[panel, group]], `round ${round}: owner`);
    assert.deepEqual(motion("submit_track").map(([, id, { track }]) => [id, track.group_id]), [[track, group]], `round ${round}: track group`);
    remount("fade");
    value = next(value);
    assert.equal(node("track"), track);
    assert.deepEqual(groups(), [[panel, group]], `round ${round}: restored owner`);
    assert.deepEqual(fades(), [], `round ${round}: no replay`);
    assert.deepEqual(opacity(), [["attr", track, "opacity", value]], `round ${round}: value`);
  }
  const from = value;
  click("fade");
  value = next(value);
  assert.deepEqual(fades(), [[track, group, from, value]]);
  assert.deepEqual(opacity(), [["attr", track, "opacity", value]]);
});
