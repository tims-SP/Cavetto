// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import vm from "node:vm";
import { debugBundle } from "./foundation-bundle.js";

function checkSettings(bundle: "shell" | "shell-deck") {
  const { file, source } = debugBundle(bundle);
  const operations: unknown[][] = [];
  const warnings: string[] = [];
  const scene = vm.createContext({
    console: { ...console, warn: (...args: unknown[]) => warnings.push(args.join(" ")) },
    queueMicrotask, setTimeout, clearTimeout, performance,
    cavettoEmit: (batch: string) => operations.push(...JSON.parse(batch)),
  });
  vm.runInContext(source, scene, { filename: file });
  let revision = 0;
  const update = (extra = {}, running = true, workspace = {}) => {
    operations.length = 0;
    scene.__cavettoReceive({ type: "state", value: {
      selected: "home", skin: bundle === "shell" ? "columns" : "deck", rail: false, ...extra,
      workspace: {
        section: "settings", platform: "web", theme: "dark", revision: ++revision,
        managerAvailable: false, controlAvailable: false, installed: [], tasks: [],
        apps: [
          { name: "reader", version: 1, running, visible: running },
          { name: "files", version: 1, running: true },
          { name: "books", version: 1, running: true },
        ],
        ...workspace,
      },
    } });
    scene.__cavettoTick();
  };
  function click(publicId: string, expected: Record<string, string> | null, targetNodeId?: number) {
    operations.length = 0;
    scene.__cavettoDispatchEvent({ publicId, eventType: "click", targetNodeId });
    scene.__cavettoTick();
    assert.deepEqual(JSON.parse(scene.__cavettoReceive({ type: "drain" })), expected, publicId);
  }
  function checkText(...values: string[]) {
    for (const value of values) {
      assert.ok(operations.some(op => op[0] === "text" ? op[2] === value :
        op[0] === "create" && op[2] === "text" && op[4] === value), bundle + ": " + value);
    }
  }

  update({ disabled: ["video"], unavailable: ["images"], failed: ["books"] });
  click("settings-open-runtime", null);
  checkText("Scene revision 1", "Reader · In layout", "Board · Status unavailable", "Files · Running",
    "Images · Not installed", "Video · Disabled", "Books · Could not load");
  // Pagination and sorting use the actual host-projected app rows.
  click("settings-runtime-page-size", null);
  checkText("Page 1 of 2");
  click("settings-runtime-next", null);
  checkText("Images · Not installed", "Reader · In layout", "Video · Disabled", "Page 2 of 2");
  click("settings-runtime-previous", null);
  checkText("Board · Status unavailable", "Books · Could not load", "Files · Running");
  click("settings-runtime-table-sort-name", null);
  checkText("Images · Not installed", "Reader · In layout", "Video · Disabled");
  click("settings-runtime-next", null);
  checkText("Board · Status unavailable", "Books · Could not load", "Files · Running");
  click("settings-runtime-page-size", null);
  click("settings-runtime-table-sort-name", null);
  click("settings-runtime-split-toggle", null);
  checkText("Left 35% · Right 65%");
  click("settings-runtime-panels-control-inc", null);
  checkText("Left 40% · Right 60%");
  click("settings-runtime-page-size", null);
  click("settings-runtime-next", null);
  checkText("Page 2 of 2");
  click("settings-runtime-split-toggle", null);
  click("settings-runtime-previous", null);
  checkText("Page 1 of 2");
  click("settings-runtime-page-size", null);
  click("settings-runtime-split-toggle", null);
  checkText("Left 40% · Right 60%");
  click("settings-runtime-split-toggle", null);
  click("settings-run-books", null);
  click("settings-run-video", null);
  click("settings-run-images", null);
  click("settings-run-board", null);
  click("settings-run-reader", { action: "reader" });
  click("settings-runtime-apps", { action: "workspace", section: "apps" });
  click("settings-runtime-refresh", { action: "workspace", section: "settings" });

  // A new host projection must update the mounted view and retire stale actions.
  update({}, false);
  checkText("Scene revision 2", "Books · Running", "Reader · Stopped");
  click("settings-run-reader", null);
  click("settings-run-books", { action: "books" });
  update({ failed: ["books", "files"] });
  checkText("Files · Could not load");
  checkText("Books · Could not load");
  click("settings-run-books", null);
  click("settings-runtime-files", null);
  click("settings-back", null);
  click("settings-run-files", null);
  const created = (id: string) => operations.some(op => op[0] === "attr" && op[2] === "id" && op[3] === id);
  click("settings-open-privacy", null);
  assert.ok(!created("settings-private-storage"));
  click("settings-private-storage", null);
  const journal = { id: "org.example.notes", label: "Journal", version: 1, enabled: true,
    publisher: "f".repeat(64), digest: "a".repeat(64), capabilities: ["storage.app"] };
  const picker = { ...journal, id: "org.storage.app", label: "storage.app", capabilities: ["file.picker"] };
  const desktop = (section: string, extra = {}) => update({}, true, {
    platform: "linux", managerAvailable: true, section, installed: [picker, journal], ...extra,
  });
  desktop("settings");
  assert.ok(created("settings-private-storage"));
  click("settings-private-storage", { action: "workspace", section: "apps" });
  desktop("apps");
  assert.ok(created("apps-manage") && created("access-declarations"));
  checkText("org.example.notes · v1", "Declared · storage.app");
  assert.ok(!operations.some(op => op.includes("org.storage.app · v1")), "app IDs never imply a declaration");
  const review = { action: "review_installed_access", id: journal.id, capability: "storage.app" };
  desktop("apps", { platform: "web" });
  checkText("Match the app ID and version. Choose Check access or Refresh access on that row to block or restore private storage.");
  click("access-storage-1", review);
  desktop("apps");
  checkText("Choose Manage packages, then match the app ID and version. Choose Manage → Storage access to check current access, block it or restore it.");
  click("access-storage-0", null);
  click("access-storage-1", review);
  const policy = (state: string, capability = "storage.app") => ({ ...journal, access: { capability, state } });
  desktop("apps", { installed: [picker, policy("checking")] });
  checkText("Checking access…");
  click("access-storage-1", null);
  desktop("apps", { installed: [picker, policy("granted")] });
  checkText("Storage allowed");
  click("apps-manage", { action: "manage_apps" });
  desktop("apps", { managerOpen: true, installed: [picker, policy("granted")] });
  checkText("Check again when the manager closes.");
  assert.ok(created("apps-manager-open"));
  click("access-storage-1", null);
  click("apps-manage", null);
  desktop("apps", { installed: [picker, policy("denied")] });
  checkText("Access blocked");
  click("access-storage-1", review);
  desktop("apps", { installed: [picker, policy("revoked")] });
  checkText("Access revoked");
  desktop("apps", { installed: [picker, policy("unsupported")] });
  checkText("Unsupported on this platform");
  desktop("apps", { installed: [picker, policy("unavailable")] });
  checkText("Could not verify access. Close the app and try again.");
  desktop("apps", { installed: [picker, policy("granted", "file.picker")] });
  checkText("Check access");
  desktop("apps", { installed: [{ ...policy("granted"), running: true }] });
  checkText("Close the app before reviewing access.");
  click("access-storage-0", null);
  desktop("apps", { installed: [{ ...journal, enabled: false }] });
  checkText("App disabled.");
  // A review follows a verified release, never its position in the list.
  desktop("apps", { installed: [policy("granted"), picker] });
  assert.ok(!created("access-changed"));
  click("access-storage-0", review);
  click("apps-manage", { action: "manage_apps" });
  const replacement = { ...journal, digest: "b".repeat(64) };
  desktop("apps", { managerOpen: true, installed: [replacement] });
  assert.ok(!created("access-changed"));
  desktop("apps", { catalogLoading: true, installed: [] });
  assert.ok(!created("access-changed"));
  desktop("apps", { installed: [picker, replacement] });
  checkText("The app changed or was removed. Check access again if it’s listed.");
  assert.ok(created("access-changed"));
  click("access-storage-0", null);
  click("access-storage-1", review);
  desktop("apps", { installed: [picker, { ...replacement, access: policy("denied").access }] });
  checkText("Access blocked");
  assert.ok(!created("access-changed"));
  desktop("apps", { installed: [{ ...journal, publisher: null }] });
  assert.ok(created("access-incomplete") && !created("access-empty") && !created("access-changed"));
  desktop("apps", { installed: [] });
  assert.ok(created("access-changed"));
  desktop("apps", { installed: [], catalogIncomplete: true });
  assert.ok(created("access-incomplete") && !created("access-empty"));
  desktop("apps", { installed: [] });
  assert.ok(created("access-empty"));
  click("access-all", null);
  assert.ok(created("apps-empty"));
  desktop("settings");
  click("settings-open-privacy", null);
  click("settings-feed-requests", { action: "workspace", section: "apps" });
  desktop("apps");
  checkText("org.storage.app · v1", "Declared · file.picker");
  const held = operations.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "access-feed-0")?.[1];
  assert.ok(typeof held === "number");
  desktop("apps", { installed: [{ ...picker }, { ...journal }] });
  assert.ok(!created("access-feed-0"), "the same release keeps its focused review control");
  desktop("apps", { installed: [{ ...picker, digest: "d".repeat(64) }] });
  assert.ok(created("access-feed-0"), "a replacement digest takes a new control");
  click("access-feed-0", null, held);
  desktop("apps", { platform: "web" });
  checkText("Feed requests for installed apps are unavailable on the web.");
  desktop("apps");
  click("access-feed-0", { action: "review_installed_access", id: picker.id, capability: "file.picker" });
  desktop("apps", { installed: [{ ...picker, access: { capability: "file.picker", state: "not_requested" } }] });
  checkText("Choose a feed each time");
  desktop("apps", { managerAvailable: false, installed: [] });
  click("apps-manage", null);
  desktop("apps");
  assert.ok(created("apps-info-0") && !created("access-declarations"));
  assert.deepEqual(warnings, []);
}

checkSettings("shell");
checkSettings("shell-deck");
