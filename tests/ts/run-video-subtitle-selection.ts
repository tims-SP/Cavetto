// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("video");
const a = { id: "a", name: "a.mp4", title: "A" };
const b = { id: "b", name: "b.mp4", title: "B" };
function open() {
  const nodes = new Map<string, number>();
  const scene = vm.createContext({
    console, queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit(batch: string) {
      for (const [op, node, attr, value] of JSON.parse(batch)) {
        if (op === "attr" && attr === "id") nodes.set(value, node);
      }
    },
  });
  vm.runInContext(source, scene, { filename: file });
  function drain() {
    scene.__cavettoTick();
    return JSON.parse(scene.__cavettoReceive({ type: "drain" }));
  }
  function queue(current: string, extra: object = {}) {
    scene.__cavettoReceive({ type: "state", value: {
      playlist: [a, b], current, available: [a.name, b.name], position: 1.8, playing: false,
      playback: "local", subtitle_capable: true, subtitle_files: ["a.srt", "b.vtt"], ...extra,
    } });
  }
  function show(current: string, extra?: object) {
    queue(current, extra);
    assert.equal(drain(), null);
  }
  function click(publicId: string, expected: object | null = null, targetNodeId?: number) {
    scene.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId });
    assert.deepEqual(drain(), expected, publicId);
  }
  function node(id: string) {
    const target = nodes.get(id);
    assert.ok(target, id);
    return target;
  }
  return { show, queue, click, node };
}

const video = open();
const loaded = { subtitle_loaded: true };
const load = (path: string) => ({ action: "video_subtitle_file", path });
video.show(a.id);
video.click("video-subtitle", load("a.srt"));
video.show(b.id);
video.click("video-caption-next");
video.click("video-subtitle", load("b.vtt"));
video.show(b.id, loaded);
const oldLoad = video.node("video-subtitle");
const oldClear = video.node("video-clear-subtitle");
video.show(a.id, loaded);
video.click("video-subtitle", load("a.srt"));
video.click("video-subtitle", null, oldLoad);
video.click("video-clear-subtitle", null, oldClear);
video.show(b.id, { ...loaded, playlist: [b, a], position: 2.3 });
video.click("video-subtitle", load("b.vtt"));
// Late selection events must not alter B's candidate while A is arriving.
for (const control of ["video-caption-prev", "caption-pick-0"]) {
  video.queue(a.id, loaded);
  video.click(control);
  video.show(b.id, loaded);
  video.click("video-subtitle", load("b.vtt"));
}
video.queue(a.id, loaded);
video.click("video-clear-subtitle");
video.click("video-clear-subtitle", { action: "video_subtitle_clear" });
// Removing then reimporting the same path reuses its ID, but not its selection.
video.show(a.id, { playlist: [a] });
video.show(b.id);
video.click("video-subtitle", load("a.srt"));

// A fresh VM knows there is a saved copy, but not which file supplied it.
const restored = open();
restored.show(b.id, { ...loaded, playback: "browser" });
restored.click("video-subtitle");
restored.click("caption-pick-1");
restored.click("video-subtitle", load("b.vtt"));
restored.show(b.id, { ...loaded, subtitle_files: ["b.vtt", "a.srt"], position: 4 });
restored.click("video-subtitle", load("b.vtt"));
restored.show(b.id, { ...loaded, subtitle_files: [], subtitle_invalid: true });
restored.click("video-subtitle");
restored.click("video-clear-subtitle", { action: "video_subtitle_clear" });
// A lone remaining source may belong to a different movie, too.
restored.show(b.id, { ...loaded, subtitle_files: ["other.srt"] });
restored.click("video-subtitle");
restored.click("caption-pick-0");
restored.click("video-subtitle", load("other.srt"));
restored.queue(a.id, loaded);
restored.click("video-subtitle");
restored.show(b.id, { ...loaded, subtitle_capable: false });
restored.click("video-clear-subtitle");
restored.show(b.id, loaded);
restored.click("video-subtitle");
restored.click("video-caption-prev");
restored.click("video-subtitle", load("b.vtt"));
console.log("VIDEO_SUBTITLE_SELECTION_OK");
