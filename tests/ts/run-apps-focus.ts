// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
// Compiled App evidence only: retained editor identity, not OS focus or physical typing.
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

for (const bundle of ["shell", "shell-deck"]) {
  const { file, source } = debugBundle(bundle);
  const ids = new Map<string, number>();
  const values = new Map<number, unknown>();
  const app = vm.createContext({ console, performance, queueMicrotask, setTimeout, clearTimeout,
    cavettoEmit(raw: string) {
      for (const [op, node, attr, value] of JSON.parse(raw)) {
        if (op === "attr" && attr === "id") ids.set(value, node);
        if (op === "attr" && attr === "value") values.set(node, value);
      }
    },
  });
  vm.runInContext(source, app, { filename: file });
  const item = (id: string, label: string) => ({ id, label, enabled: true, version: 1,
    publisher: "f".repeat(64), digest: "c".repeat(64), capabilities: ["storage.app"] });
  const installed = [item("org.example.notes", "Notes"), item("org.example.calendar", "Calendar")];
  const receive = (section: string, entries = installed, catalogLoading = false) => {
    app.__cavettoReceive({ type: "state", value: { selected: "home",
      skin: bundle === "shell" ? "columns" : "deck", workspace: {
        section, platform: "linux", managerAvailable: true, installed: entries, apps: [], catalogLoading,
      } } });
  };
  const state = (section: string, entries = installed) => {
    receive(section, entries);
    app.__cavettoTick();
  };
  const drain = () => JSON.parse(app.__cavettoReceive({ type: "drain" }));
  const click = (publicId: string, expected: object | null) => {
    app.__cavettoDispatchEvent({ publicId, eventType: "click" });
    app.__cavettoTick();
    assert.deepEqual(drain(), expected, publicId);
  };
  let epoch = 0;
  const input = (publicId: string, value: string, targetNodeId?: number) => {
    assert.equal(app.__cavettoDispatchEvent({ publicId, targetNodeId, eventType: "input",
      value, inputEpoch: ++epoch }), true, "retained editor must accept the next input candidate");
    app.__cavettoTick();
    assert.equal(drain(), null);
  };
  const navigate = (section: string) => {
    click("nav-" + section, { action: "workspace", section });
    state(section);
  };
  state("home");
  click("workspace-find", null);
  input("find-input", "cal");
  click("find-installed", { action: "workspace", section: "apps" });
  state("apps");
  const editor = ids.get("apps-search");
  assert.ok(editor);
  input("apps-search", "calen", editor);
  click("apps-launch-0", null);
  click("apps-launch-1", { action: "launch_installed", id: installed[1]!.id });
  for (let repeat = 0; repeat < 2; repeat++) {
    navigate("apps");
    assert.equal(ids.get("apps-search"), editor, "selected Apps must retain the filtered editor");
    assert.equal(values.get(editor), repeat ? "calendar" : "calen", "filter must survive the refresh");
    click("apps-launch-0", null);
    input("apps-search", "calendar", editor);
    click("apps-launch-1", { action: "launch_installed", id: installed[1]!.id });
  }
  navigate("home");
  navigate("apps");
  assert.notEqual(ids.get("apps-search"), editor, "leaving Apps starts a fresh editor on return");
  assert.equal(values.get(ids.get("apps-search")!), "");
  click("apps-launch-0", { action: "launch_installed", id: installed[0]!.id });
  click("apps-launch-1", { action: "launch_installed", id: installed[1]!.id });

  // Both the public slot and its current numeric listener identify a click.
  const button = (publicId: string) => {
    const targetNodeId = ids.get(publicId);
    assert.ok(targetNodeId, publicId);
    return { publicId, targetNodeId };
  };
  const press = (target: ReturnType<typeof button>, expected: object | null, active = true) => {
    const handled = app.__cavettoDispatchEvent({ ...target, eventType: "click", phase: "target" });
    app.__cavettoTick();
    assert.deepEqual(drain(), expected, target.publicId);
    assert.equal(handled, active, target.publicId);
  };
  const row = () => ({
    open: button("apps-launch-0"), info: button("apps-info-0"), focus: button("apps-focus-0"),
  });
  const retired = (prior: ReturnType<typeof row>) => {
    for (const target of Object.values(prior)) {
      press(target, null, false);
      assert.notEqual(button(target.publicId).targetNodeId, target.targetNodeId, target.publicId);
    }
  };
  const [notes, calendar] = installed;
  assert.ok(notes && calendar);
  const search = button("apps-search");

  // A queued press can still reach the old listener before the next tick.
  const launchNotes = { action: "launch_installed", id: notes.id };
  for (const entries of [[calendar], [{ ...notes, version: 2 }], [{ ...notes, enabled: false }],
                         [{ ...notes, running: true }]]) {
    const open = button("apps-launch-0");
    receive("apps", entries);
    press(open, null);
    state("apps");
  }
  receive("apps", installed, true);
  press(button("apps-launch-0"), null);
  state("apps");
  receive("apps", installed.map(entry => ({ ...entry })));
  press(button("apps-launch-0"), launchNotes);
  const open = button("apps-launch-0");
  assert.ok(app.__cavettoDispatchEvent({ ...search, eventType: "input", value: "calendar", inputEpoch: ++epoch }));
  press(open, null);
  assert.deepEqual(button("apps-search"), search);
  input("apps-search", "", search.targetNodeId);
  const info = button("apps-info-0");
  receive("apps", [calendar, notes]);
  press(info, null);
  assert.equal(ids.has("apps-details-1"), false, "a retired slot cannot expand the moved row");
  state("apps");
  press(button("apps-info-0"), null);
  const original = row();
  state("apps", installed.map(entry => ({ ...entry })));
  assert.deepEqual(row(), original);
  press(original.open, { action: "launch_installed", id: notes.id });

  const launchCalendar = { action: "launch_installed", id: calendar.id };
  const moved = { ...calendar, label: notes.label };
  const upgraded = { ...moved, version: 2 };
  const repacked = { ...upgraded, digest: "a".repeat(64) };
  const replacement = { ...repacked, publisher: "b".repeat(64) };
  let prior = original;
  for (const current of [moved, upgraded, repacked, replacement]) {
    state("apps", [current, notes]);
    press(button("apps-info-0"), null);
    retired(prior);
    prior = row();
    press(prior.open, launchCalendar);
  }

  // A sibling occupies the slot during removal. Returning the same release
  // restores its details without restoring its old listeners.
  state("apps", [notes]);
  state("apps", [replacement, notes]);
  retired(prior);
  assert.deepEqual(button("apps-search"), search);
  const restored = row();
  press(restored.open, launchCalendar);
  press(restored.focus, null);
  press(button("apps-back"), null);
  press(button("apps-info-0"), null);
  const focus = button("apps-focus-0");
  receive("apps", [notes]);
  press(focus, null);
  assert.equal(ids.has("apps-missing"), false, "a queued press cannot focus a removed installation");
  console.log("APPS_REPEAT_SELECTION_OK", bundle);
}
