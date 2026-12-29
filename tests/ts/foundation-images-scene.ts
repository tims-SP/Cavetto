// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
// Compiled Images controls with provider snapshots, including a fresh VM on reopen.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("images");
export const common = { name: "lake.png", favorite: false, hidden: false, edits: { brightness: 0 },
  tags: [] as string[], collections: ["Travel"], labels: "" };
export const a = { ...common, id: "a", meta: "120 bytes" };
export const b = { ...common, id: "b", meta: "345 bytes", collections: ["Travel", "Winter"] };
export const hidden = { ...b, id: "hidden", hidden: true };

export function open() {
  const nodes = new Map<string, number>();
  const counts = new Map<number, string>();
  const names = new Map<number, string>();
  const sources = new Map<number, string>();
  const rendered: string[] = [];
  const scene = vm.createContext({
    console, setTimeout, clearTimeout, queueMicrotask,
    cavettoEmit(batch: string) {
      rendered.push(batch);
      for (const [op, node, attr, value] of JSON.parse(batch)) {
        if (op === "remove") sources.delete(attr);
        if (op !== "attr") continue;
        if (attr === "id") nodes.set(value, node);
        if (attr === "name") names.set(node, value);
        if (attr === "src") sources.set(node, value);
        if (attr === "value") counts.set(node, value);
      }
    },
  });
  vm.runInContext(source, scene, { filename: file });
  function check(expected: unknown = null) {
    scene.__cavettoTick();
    assert.deepEqual(JSON.parse(scene.__cavettoReceive({ type: "drain" })), expected);
  }
  function queue(items: typeof a[], selected: string, generation?: number) {
    const imageSharing = generation === undefined ? undefined : {
      selection: { id: selected, selectionId: "token-" + selected, selectionGeneration: generation },
    };
    scene.__cavettoReceive({ type: "state", value: { items, selected, canOrganizeCollections: true, imageSharing } });
  }
  function load(items: typeof a[], selected: string, generation?: number) {
    queue(items, selected, generation);
    check();
  }
  function node(id: string) {
    const target = nodes.get(id);
    assert.ok(target, id);
    return target;
  }
  function click(publicId: string, expected: unknown = null, stale?: number) {
    const accepted = scene.__cavettoDispatchEvent({ publicId, eventType: "click", targetNodeId: stale ?? node(publicId) });
    assert.equal(accepted, stale === undefined, publicId);
    check(expected);
  }
  let inputEpoch = 0;
  function input(publicId: string, value: string) {
    assert.ok(scene.__cavettoDispatchEvent({ publicId, eventType: "input", value, inputEpoch: ++inputEpoch }));
    check();
  }
  function filterAndPick(list: string, value: string, index: number, expected: unknown) {
    const search = list + "-search", pick = list + "-pick-" + index;
    assert.ok(scene.__cavettoDispatchEvent([
      { publicId: search, targetNodeId: node(search), phase: "target", sequence: 1,
        eventType: "input", value, inputEpoch: ++inputEpoch },
      { publicId: pick, targetNodeId: node(pick), phase: "target", sequence: 2, eventType: "click" },
    ]));
    check(expected);
  }
  function expectExport(id: string) {
    click("image-export", { action: "images_export", id });
  }
  function expectPreview(src: string) {
    assert.equal(sources.get(node("image-preview")), src);
  }
  function expectMatches(count: number) {
    assert.equal(counts.get(node("image-matches")), String(count));
  }
  function search(value: string, count: number) {
    input("image-search", value);
    assert.equal(counts.get(node("image-matches")), String(count), value);
  }
  function pickName(index: number) {
    const name = names.get(node("image-pick-" + index));
    assert.ok(name);
    assert.ok(rendered.some(batch => JSON.parse(batch).some(
      ([op, , kind, , text]: unknown[]) => op === "create" && kind === "text" && text === name)));
    return name;
  }
  return { load, queue, node, click, input, search, filterAndPick, expectMatches, expectPreview, expectExport, rendered, pickName };
}
