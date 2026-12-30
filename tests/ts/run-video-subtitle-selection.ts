// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

const { file, source } = debugBundle("video");
const a = { id: "a", name: "a.mp4", title: "A" };
const b = { id: "b", name: "b.mp4", title: "B" };
function open() {
  const nodes = new Map<string, number>();
  const texts = new Map<number, string>();
  const names = new Map<number, string>();
  let timeNode: number | undefined;
  const scene = vm.createContext({
    console, queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit(batch: string) {
      for (const [op, node, attr, value, text] of JSON.parse(batch)) {
        if (op === "attr" && attr === "id") nodes.set(value, node);
        if (op === "attr" && attr === "name") names.set(node, value);
        if (op === "insert" && node === nodes.get("video-position")) timeNode = attr;
        if (op === "create" && attr === "text") texts.set(node, text);
        if (op === "text") texts.set(node, attr);
      }
    },
  });
  vm.runInContext(source, scene, { filename: file });
  function drain() {
    scene.__cavettoTick();
    return JSON.parse(scene.__cavettoReceive({ type: "drain" }));
  }
  function queue(current: string | null, extra: object = {}) {
    scene.__cavettoReceive({ type: "state", value: {
      playlist: [a, b], current, available: [a.name, b.name], position: 1.8, playing: false,
      playback: "local", subtitle_capable: true, subtitle_files: ["a.srt", "b.vtt"], ...extra,
    } });
  }
  function show(current: string | null, extra?: object) {
    texts.clear();
    queue(current, extra);
    assert.equal(drain(), null);
  }
  function press(publicId: string, targetNodeId?: number) {
    scene.__cavettoDispatchEvent({ eventType: "click", publicId, targetNodeId });
  }
  function click(publicId: string, expected: object | null = null, targetNodeId?: number) {
    press(publicId, targetNodeId);
    assert.deepEqual(drain(), expected, publicId);
  }
  function node(id: string) {
    const target = nodes.get(id);
    assert.ok(target, id);
    return target;
  }
  function rendered(text: string) {
    assert.ok(timeNode, "video-position text node");
    assert.equal(texts.get(timeNode), text);
  }
  return { show, queue, press, click, node, rendered, name: (id: string) => names.get(node(id)) };
}

const video = open();
const loaded = { subtitle_loaded: true };
const load = (path: string) => ({ action: "video_subtitle_file", path });
// Two presses may reach the realm before its single request is drained.
for (const followup of ["video-play", "video-back", "video-forward", "video-seek-start",
  "video-playlist-previous", "video-clear-subtitle", "video-import"]) {
  const batched = open();
  batched.show(a.id, { ...loaded, available: [a.name, b.name, "new.mp4"] });
  batched.press("video-playlist-next");
  batched.click(followup, { action: "video_next" }, batched.node(followup));
  batched.show(b.id);
  batched.click("video-play", { action: "video_play" });
}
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

// A playback change can arrive from the host while the highlighted row
// stays pinned. A position tick alone must keep the pending confirmation.
const removal = open();
removal.show(a.id);
removal.click("video-pick-1");
removal.click("video-remove");
const tickConfirmation = removal.node("video-remove-confirm");
removal.show(a.id, { position: 4 });
removal.click("video-remove-confirm", { action: "video_remove", id: b.id }, tickConfirmation);
removal.click("video-remove");
const beforeSwitch = removal.node("video-remove-confirm");
removal.show(b.id);
removal.click("video-remove-confirm", null, beforeSwitch);
removal.show(a.id);
removal.click("video-remove-confirm");
removal.click("video-remove");
const queuedSwitch = removal.node("video-remove-confirm");
removal.queue(b.id);
removal.click("video-remove-confirm", null, queuedSwitch);
console.log("VIDEO_SWITCH_REMOVAL_OK");

// The denied projection has no import candidate, just like the full playlist.
// Reusing an ID on regrant must not restore a hidden prompt or a pinned row.
const denied = {
  playlist: [], available: [], position: 0, surface: false, playback: "unsupported",
  subtitle_files: [], subtitle_capable: false, status: "Video storage access is unavailable.",
};
const access = open();
access.show(a.id);
access.click("video-pick-1");
access.click("video-remove");
const retired = ["video-remove-confirm", "video-play", "video-forward", "video-subtitle"]
  .map(id => ({ id, target: access.node(id) }));
access.show(null, denied);
for (const { id, target } of retired) access.click(id, null, target);
const c = { id: "c", name: "c.mp4", title: "C" };
access.show(c.id, { playlist: [c, b], available: [c.name, b.name] });
for (const { id, target } of retired) access.click(id, null, target);
access.click("video-remove-confirm");
access.click("video-remove");
access.click("video-remove-confirm", { action: "video_remove", id: c.id });
// A saved playlist can have no current video on both sides of a denial.
const idle = open();
idle.show(null);
idle.click("video-remove");
idle.show(null, denied);
idle.show(null);
idle.click("video-remove-confirm");
idle.click("video-remove");
idle.click("video-remove-confirm", { action: "video_remove", id: a.id });
console.log("VIDEO_STORAGE_SELECTION_OK");

// Adding C cancels a pending removal but must not move the highlight from
// B to the currently playing A before the index is committed.
for (const failure of [
  { status: "Could not save changes. Check available storage and try again." },
  { receipt: { status: "conflict", reason: "video already in playlist" } },
]) {
  const importing = open();
  const listed = { available: [a.name, b.name, c.name] };
  const add = { action: "video_import", path: c.name };
  importing.show(a.id, listed);
  importing.click("video-pick-1");
  importing.click("video-remove");
  const old = importing.node("video-remove-confirm");
  importing.click("video-import", add);
  importing.show(a.id, { ...listed, ...failure });
  importing.click("video-remove-confirm", null, old);
  importing.click("video-select", { action: "video_select", id: b.id });
  importing.show(b.id, listed);
  importing.click("video-import", add);
  importing.show(c.id, { ...listed, playlist: [a, b, c] });
  importing.click("video-remove");
  importing.click("video-remove-confirm", { action: "video_remove", id: c.id });
}

// A denial may already be queued when a click from the last frame arrives.
for (const id of ["video-play", "video-pause", "video-forward", "video-playlist-next",
  "video-select", "video-import", "video-remove-confirm"]) {
  const late = open();
  late.show(a.id, { playing: id === "video-pause", available: [a.name, b.name, c.name] });
  late.click("video-pick-1");
  if (id === "video-remove-confirm") late.click("video-remove");
  const target = late.node(id);
  late.queue(null, denied);
  late.click(id, null, target);
}
console.log("VIDEO_QUEUED_DENIAL_OK");

// The public action is shared. A click belongs to the playing video and
// highlighted row shown when its Scene node was mounted.
const playingA = { playlist: [a, c, b], available: [a.name, b.name, c.name], playing: true };
function highlightB() {
  const player = open();
  player.show(a.id, playingA);
  player.click("video-pick-2");
  return player;
}
const select = (id: string) => ({ action: "video_select", id });
const changed = highlightB();
const forB = changed.node("video-select");
changed.click("video-pick-1");
changed.click("video-select", null, forB);
const forC = changed.node("video-select");
assert.notEqual(forB, forC);
changed.click("video-select", select(c.id), forC);

// An unrelated stale click must not cancel a confirmation for C.
const pending = highlightB();
const staleSelect = pending.node("video-select");
pending.click("video-pick-1");
pending.click("video-remove");
pending.click("video-select", null, staleSelect);
pending.click("video-remove-confirm", { action: "video_remove", id: c.id });

// Selection survives new objects, a tick and a reordered list with the same IDs.
const tick = highlightB();
const onTick = tick.node("video-select");
tick.queue(a.id, { ...playingA, position: 4, playlist: [{ ...b }, { ...c }, { ...a }] });
tick.click("video-select", select(b.id), onTick);
assert.equal(tick.node("video-select"), onTick);

// Removing B can be queued while its button is still mounted.
const missing = highlightB();
const beforeRemoval = missing.node("video-select");
missing.queue(a.id, { ...playingA, playlist: [a, c] });
missing.click("video-select", null, beforeRemoval);
missing.click("video-pick-1");
missing.show(a.id, playingA);
missing.click("video-pick-2");
missing.click("video-select", null, beforeRemoval);
missing.click("video-select", select(b.id));

// A host switch and removal of A can both leave B highlighted.
for (const update of ["show", "queue"] as const) {
  for (const playlist of [playingA.playlist, [c, b]]) {
    const switched = highlightB();
    const before = switched.node("video-select");
    switched[update](c.id, { ...playingA, playlist, playing: false });
    switched.click("video-select", null, before);
    switched.click("video-select", select(b.id));
  }
}
// Two different paths can have the same compact prefix. Keep their buttons
// distinguishable even when a position tick reorders the playlist.
const paths = open();
const prefix = "Imports/Wildlife expedition uncut episode 2025 - ";
const north = { id: "north", name: prefix + "North.mp4", title: "North.mp4" };
const south = { id: "south", name: prefix + "South.mp4", title: "South.mp4" };
paths.show(a.id, { playlist: [a, north, south] });
const northName = paths.name("video-pick-1");
const southName = paths.name("video-pick-2");
assert.notEqual(northName, southName);
assert.ok(northName?.endsWith("North.mp4") && southName?.endsWith("South.mp4"));
paths.show(a.id, { position: 4, playlist: [a, south, north] });
assert.equal(paths.name("video-pick-1"), southName);
assert.equal(paths.name("video-pick-2"), northName);
paths.click("video-pick-1");
paths.click("video-select", select(south.id));
console.log("VIDEO_SELECT_TARGET_OK");

for (const update of ["show", "queue"] as const) {
  for (const id of ["video-play", "video-pause", "video-forward", "video-back",
    "video-playlist-next", "video-playlist-previous"]) {
    const transport = open();
    const state = { ...playingA, playing: id === "video-pause" };
    transport.show(a.id, state);
    const beforeSwitch = transport.node(id);
    transport[update](b.id, state);
    transport.click(id, null, beforeSwitch);
  }
  const next = open();
  next.show(a.id, playingA);
  const oldStep = next.node("video-playlist-next");
  next[update](a.id, { ...playingA, playlist: [a, b, c] });
  next.click("video-playlist-next", null, oldStep);
  const newStep = next.node("video-playlist-next");
  next.queue(a.id, { ...playingA, playlist: [a, b, c], position: 3 });
  next.click("video-playlist-next", { action: "video_next" }, newStep);
  const track = open();
  track.show(a.id);
  track.click("caption-pick-1");
  const loadPress = track.node("video-subtitle");
  track[update](a.id, loaded);
  track.click("video-subtitle", null, loadPress);
  track.click("video-subtitle", load("b.vtt"));

  const removed = highlightB();
  removed.click("video-remove");
  const confirm = removed.node("video-remove-confirm");
  removed[update](a.id, { ...playingA, playlist: [a, c], available: [a.name, c.name] });
  if (update === "queue") removed.click("video-remove-confirm", null, confirm);
  removed.show(a.id, playingA);
  removed.click("video-remove-confirm");
  removed.click("video-remove");
  removed.click("video-remove-confirm", { action: "video_remove", id: b.id });
}

// Without a saved track the list may fall back. Loading it needs a new click.
const captions = open();
captions.show(a.id);
captions.click("caption-pick-1");
const beforeRefresh = captions.node("video-subtitle");
captions.queue(a.id, { subtitle_files: ["a.srt"] });
captions.click("video-subtitle", null, beforeRefresh);
captions.click("video-subtitle", load("a.srt"));
// A delayed press must not pin a path that is still listed but no
// longer the displayed neighbor or the latest import from Files.
for (const [control, expected] of [
  ["video-caption-next", "c.vtt"],
  ["video-caption-prev", "b.vtt"],
  ["video-subtitle-use-latest", "c.vtt"],
] as const) {
  const list = open();
  list.show(a.id, { subtitle_files: ["a.srt", "b.vtt", "c.vtt"], recentImport: "b.vtt" });
  const former = list.node(control);
  const changed = { subtitle_files: ["a.srt", "c.vtt", "b.vtt"], recentImport: "c.vtt" };
  list.queue(a.id, changed);
  list.click(control, null, former);
  list.click("video-subtitle", load("a.srt"));
  const current = list.node(control);
  list.queue(a.id, { ...changed, position: 8 });
  list.click(control, null, current);
  list.click("video-subtitle", load(expected));
}
const lone = open();
lone.show(a.id, { ...loaded, subtitle_files: ["b.vtt"] });
const lonePress = lone.node("caption-pick-0");
lone.queue(a.id, loaded);
lone.click("caption-pick-0", null, lonePress);
lone.click("video-subtitle");
console.log("VIDEO_SUBTITLE_REFRESH_OK");

// A filename or playlist row can change owners while keeping its public index.
for (const update of ["show", "queue"] as const) {
  const rows = open();
  rows.show(a.id, playingA);
  const oldC = rows.node("video-pick-1");
  rows[update](a.id, { ...playingA, playlist: [a, b] });
  rows.click("video-pick-1", null, oldC);
  rows.click("video-select");
  rows.show(a.id, playingA);
  rows.click("video-select"); // No hidden pin for C after its return.
  const latestC = rows.node("video-pick-1");
  rows.show(a.id, { ...playingA, position: 4, playlist: playingA.playlist.map(entry => ({ ...entry })) });
  rows.click("video-pick-1", null, latestC);
  rows.click("video-select", select(c.id));

  const tracks = open();
  tracks.show(a.id, { subtitle_files: ["a.srt", "b.vtt", "c.vtt"] });
  const oldB = tracks.node("caption-pick-1");
  tracks[update](a.id, { subtitle_files: ["a.srt", "c.vtt"] });
  tracks.click("caption-pick-1", null, oldB);
  tracks.click("video-subtitle", load("a.srt"));
  tracks.click("caption-pick-1");
  tracks.click("video-subtitle", load("c.vtt"));
}
console.log("VIDEO_ROW_TARGET_OK");

// Returning to the same movie restores the file preference, not the retired
// buttons. Exercise the actual numeric listener path used by the host.
for (const playing of [false, true]) {
  const player = open();
  player.show(a.id);
  player.click("caption-pick-1");
  const state = { ...loaded, playing, playback: "browser" };
  const toggle = playing ? "video-pause" : "video-play";
  player.show(a.id, state);
  const retired = [toggle, "video-back", "video-forward", "video-subtitle",
    "video-clear-subtitle", "video-caption-next", "caption-pick-0"]
    .map(id => [id, player.node(id)] as const);
  player.show(b.id, state);
  player.show(a.id, state);
  for (const [id, node] of retired) {
    assert.notEqual(player.node(id), node, id);
    player.click(id, null, node);
  }
  player.click("video-subtitle", load("b.vtt"));
  player.click(toggle, { action: playing ? "video_pause" : "video_play" });
  const back = player.node("video-back");
  player.queue(a.id, { ...state, position: 12, playlist: [{ ...a }, { ...b }] });
  player.click("video-back", { action: "video_seek", position: 2 }, back);
  assert.equal(player.node("video-back"), back);
}
console.log("VIDEO_RETURN_TARGET_OK");

// Replay the exact requested offset as a saved, inactive movie would.
const stepper = open();
stepper.show(a.id, { position: 16.15 });
stepper.rendered("16.2s · Paused");
const back = 16.15 - 10;
stepper.click("video-back", { action: "video_seek", position: back });
stepper.show(a.id, { position: back });
stepper.rendered("6.2s · Paused");
stepper.click("video-forward", { action: "video_seek", position: back + 10 });
stepper.show(a.id, { position: back + 10 });
stepper.rendered("16.2s · Paused");
stepper.show(a.id, { position: 6.149999 });
stepper.rendered("6.1s · Paused");
stepper.show(a.id, { position: 6.150001, playing: true });
stepper.rendered("6.2s · Playing");
stepper.show(a.id, { position: 6.150001 });
stepper.rendered("6.2s · Paused");
stepper.click("video-back", { action: "video_seek", position: 0 });
stepper.show(a.id, { position: 0 });
stepper.rendered("0.0s · Paused");
stepper.show(a.id, { position: 86399.95 });
stepper.click("video-forward", { action: "video_seek", position: 86400 });
stepper.show(a.id, { position: 86400, playing: true });
stepper.rendered("86400.0s · Playing");
console.log("VIDEO_STEP_LABEL_OK");
