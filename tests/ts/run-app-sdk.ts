/**
 * Exercise the actual npm archive and public CLI in a fresh external project.
 * node:vm below checks Scene mutations with a host stub. Linux and Web have
 * separate input, rendering, persistence and installation acceptance suites.
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { SourceMap } from "node:module";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";
import vm from "node:vm";

const root = process.cwd();
const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "cavetto sdk "));
const project = path.join(scratch, "notes");
const main = path.join(project, "src/main.tsx");
const config = path.join(project, "cavetto.json");
const debug = path.join(project, "dist/app.debug.js");
const release = path.join(project, "dist/app.js");

function npm(cwd: string, args: string[], failure?: RegExp): void {
  const npmCli = process.env.npm_execpath;
  assert(npmCli, "Run via npm run test:app-sdk");
  const result = spawnSync(process.execPath, [npmCli, ...args], {
    cwd, encoding: "utf8", timeout: 300_000,
    env: { ...process.env, npm_config_audit: "false", npm_config_fund: "false", npm_config_prefer_offline: "true" },
  });
  if (result.error) throw result.error;
  const log = result.stdout + result.stderr;
  if (failure) {
    assert.notEqual(result.status, 0, "Unexpected success: npm " + args.join(" "));
    assert.match(log, failure);
  } else {
    assert.equal(result.status, 0, log);
  }
}

function digest(file: string): string {
  return createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

function checkBundle(bundle: string): void {
  const isDebug = bundle === debug;
  const manifest = JSON.parse(fs.readFileSync(bundle + ".manifest.json", "utf8"));
  assert.equal(manifest.artifact_id, "org.example.notes");
  assert.equal(manifest.name, "我的笔记");
  assert.equal(manifest.version, 1);
  assert.deepEqual(manifest.capabilities, ["storage.app"]);
  assert(!("resourceReview" in manifest));
  assert.equal(manifest.framework, "solid");
  assert.equal(manifest.artifact_format, "source_js");
  assert.equal(manifest.build_profile, isDebug ? "debug" : "release");
  assert.equal(manifest.artifact_digest, digest(bundle));
  assert.equal(manifest.code_revision, "rev-" + digest(bundle).slice(0, 12));
  assert(!("installation" in manifest));
  const sources = new Set();
  for (const mod of manifest.modules) {
    const source = mod.module_id;
    assert.equal(typeof source, "string");
    assert(!path.isAbsolute(source) && !source.startsWith("../"), source);
    assert.equal(mod.digest, digest(path.join(project, source)), source);
    assert.equal(mod.hmr_accepted, false);
    assert(!sources.has(source));
    sources.add(source);
  }
  assert(sources.has("src/main.tsx"));
  const text = fs.readFileSync(bundle, "utf8");
  if (isDebug) {
    assert.equal(manifest.sourcemap_file, "app.debug.js.map");
    assert.equal(manifest.sourcemap_digest, digest(bundle + ".map"));
    const marker = "//# sourceMappingURL=data:application/json;base64,";
    const position = text.lastIndexOf(marker);
    assert.notEqual(position, -1);
    const map = fs.readFileSync(bundle + ".map");
    assert.deepEqual(Buffer.from(text.slice(position + marker.length), "base64"), map);
    const { sources, sourcesContent } = JSON.parse(map.toString("utf8"));
    assert.equal(sourcesContent[sources.indexOf("../src/main.tsx")], fs.readFileSync(main, "utf8"));
  } else {
    assert.equal(manifest.sourcemap_file, null);
    assert.equal(manifest.sourcemap_digest, null);
    assert(!fs.existsSync(bundle + ".map"));
    assert(!text.includes("sourceMappingURL="));
    const debugMarkers = /__cavetto(?:Read)?DevOwnership|parent_instance_id|generated_column/;
    assert(!debugMarkers.test(text), "The release app retained debug ownership code");
    const published = path.join(project, "node_modules/@cavetto/sdk/dist/release");
    for (const file of fs.readdirSync(published).filter(name => name.endsWith(".js"))) {
      assert(!debugMarkers.test(fs.readFileSync(path.join(published, file), "utf8")),
        "Published release chunk retained debug ownership code: " + file);
    }
  }
}

type StorageCall = (capability: string, action: string, payload: string) => unknown;

async function run(bundle: string, call?: StorageCall, expected = "note-input") {
  const ops: unknown[][] = [];
  const ids = new Map<string, number>();
  const instances = new Map<string, Set<number>>();
  const props = new Map<number, Map<string, unknown>>();
  const host = vm.createContext({
    console, queueMicrotask, setTimeout, clearTimeout, performance,
    __cavettoCapabilityCall: call,
    cavettoEmit(raw: string) {
      for (const op of JSON.parse(raw)) {
        ops.push(op);
        const [kind, id, name, value] = op;
        if (kind === "attr") {
          if (name === "id") {
            ids.set(value, id);
            if (!instances.has(value)) instances.set(value, new Set());
            instances.get(value)?.add(id);
          }
          if (!props.has(id)) props.set(id, new Map());
          props.get(id)?.set(name, value);
        }
      }
    },
  });
  vm.runInContext(fs.readFileSync(bundle, "utf8"), host, { filename: bundle, timeout: 10_000 });
  async function settle() {
    await Promise.resolve();
    await host.__cavettoTick();
  }
  await settle();
  const target = ops.find(op => op[0] === "attr" && op[2] === "id" && op[3] === expected)?.[1];
  assert.equal(typeof target, "number");
  let epoch = 0;
  if (bundle === debug) {
    const own = host.__cavettoDevOwnership;
    const owner = own.instances[own.nodeToInstance[Number(target)]];
    const map = new SourceMap(JSON.parse(fs.readFileSync(bundle + ".map", "utf8")));
    const entry = map.findEntry(owner.generated_line - 1, owner.generated_column);
    assert("originalSource" in entry);
    assert.equal(entry.originalSource, "../src/main.tsx");
    const line = fs.readFileSync(main, "utf8").split("\n")[entry.originalLine];
    assert(line?.includes(expected), "component should resolve to the corresponding JSX element, got " + line);
  } else {
    assert.equal(host.__cavettoDevOwnership, undefined);
    assert.equal(host.__cavettoReadDevOwnership, undefined);
  }
  return {
    instanceCount(publicId: string) {
      return instances.get(publicId)?.size ?? 0;
    },
    owner(publicId: string) {
      const id = ids.get(publicId);
      assert(id, "Expected a previously mounted control " + publicId);
      return host.__cavettoDevOwnership.nodeToInstance[id] as string | undefined;
    },
    ownerChain(publicId: string, jsxId: string) {
      const id = ids.get(publicId);
      assert(id);
      const { nodeToInstance, instances: components } = host.__cavettoDevOwnership;
      const labels: string[] = [];
      const seen = new Set<string>();
      const map = new SourceMap(JSON.parse(fs.readFileSync(bundle + ".map", "utf8")));
      let current = nodeToInstance[id];
      while (current) {
        assert(!seen.has(current), "cyclic ownership");
        seen.add(current);
        const component = components[current];
        labels.push(component.component_name);
        const source = map.findEntry(component.generated_line - 1, component.generated_column);
        if ("originalSource" in source && source.originalSource === "../src/main.tsx") {
          const line = fs.readFileSync(main, "utf8").split("\n")[source.originalLine];
          if (line?.includes('id="' + jsxId + '"')) return labels;
        }
        current = component.parent_instance_id;
      }
      assert.fail(publicId + " did not resolve to JSX for " + jsxId + ": " + labels.join(" → "));
    },
    ownerCount() {
      return JSON.parse(host.__cavettoReadDevOwnership()).length as number;
    },
    attribute(publicId: string, key: string) {
      const id = ids.get(publicId);
      assert(id, "Expected control " + publicId);
      return props.get(id)?.get(key);
    },
    async dispatch(publicId: string, eventType: string, value?: unknown) {
      ops.length = 0;
      host.__cavettoDispatchEvent({ publicId, eventType, value });
      await settle();
    },
    hasText(text: string) {
      return ops.some(op => op[0] === "text" && op[2] === text
        || op[0] === "create" && op[2] === "text" && op[4] === text);
    },
    hasValue(value: string) {
      return ops.some(op => op[0] === "attr" && op[2] === "value" && op[3] === value);
    },
    async input(value: string) {
      ops.length = 0;
      host.__cavettoDispatchEvent({
        target_node_id: target, public_id: expected, event_type: "input",
        input_epoch: ++epoch, value, text: value, phase: "target",
      });
      await settle();
      assert(ops.some(op => op[0] === "attr" && op[1] === target && op[2] === "inputEpoch" && op[3] === epoch));
    },
    async receive(message: unknown) {
      ops.length = 0;
      const accepted = host.__cavettoReceive(message);
      await new Promise<void>(resolve => setImmediate(resolve));
      await settle();
      return accepted as boolean;
    },
    async click(publicId = "save-note") {
      ops.length = 0;
      host.__cavettoDispatchEvent({ publicId, eventType: "click" });
      await new Promise<void>(resolve => setImmediate(resolve));
      await settle();
    },
  };
}

async function checkScene(bundle: string): Promise<void> {
  let saved: unknown = null;
  let revoked = false;
  const storage: StorageCall = (capability, action, raw) => {
    assert.equal(capability, "storage.app");
    const { key, value } = JSON.parse(raw);
    assert.equal(key, "note");
    if (revoked) return { status: "denied" };
    if (action === "get") return { key, value: saved };
    assert.equal(action, "set");
    saved = value;
    return { key, ok: true };
  };
  const app = await run(bundle, storage);
  assert(app.hasText("我的笔记") && app.hasText("No saved note"));
  const note = "Library · 复习 😀";
  await app.input(note);
  assert(app.hasText("Unsaved changes") && app.hasValue(note));
  await app.click();
  assert.equal(saved, note);
  assert(app.hasText("Saved"));

  const restart = await run(bundle, storage);
  assert(restart.hasValue(note) && restart.hasText("Restored"));
  revoked = true;
  await restart.input("Different");
  await restart.click();
  assert(restart.hasText("Not saved · DENIED"));
  assert.equal(saved, note);
  const unsupported = await run(bundle);
  assert(unsupported.hasText("Storage unavailable · UNSUPPORTED_CAPABILITY"));
  const mismatch = await run(bundle, () => ({ key: "wrong", value: note }));
  assert(mismatch.hasText("Storage unavailable · STORAGE_ERROR"));
  const denied = await run(bundle, storage);
  assert(denied.hasText("Storage unavailable · DENIED"));
  revoked = false;
  await restart.input("界".repeat(22_000));
  await restart.click();
  assert(restart.hasText("Not saved · INVALID_ARGUMENT"));
  assert.equal(saved, note);
}

// Exercise both published package exports as a consumer. This stub probes the
// SDK's argument and response handling, not whether a host grants access.
function checkCapabilityModules(conditions: string[]): void {
  const test = spawnSync(process.execPath, [...conditions, "--input-type=module", "-e", `
    import assert from "node:assert/strict";
    import { clipboard, notifications, onAdmissionAvailable, picker, readAdmissionResult, storage } from "@cavetto/sdk";
    // Only the real SDK export is used to test capability availability.
    // Supplied replies below exercise the app's consumer, without a trusted host.
    const saved = Object.freeze({
      taskId: "00000000-0000-4000-8000-000000000001",
      committedCursor: Object.freeze(Array(32).fill(17)),
      count: 0,
    });
    const key = "task-consumption";
    const before = { taskId: saved.taskId, committedCursor: saved.committedCursor };
    const after = { taskId: saved.taskId, committedCursor: Object.freeze(Array(32).fill(43)) };
    const terminal = {
      snapshot: { id: saved.taskId, status: { Succeeded: {
        name: "fixture.txt", bytes: 7,
        sha256: "ed7002b439e9ac845f22357d822bac1444730fbdb6016d3ec9432297b9ec9f73",
      } } },
      cursor: after.committedCursor,
    };
    let state = saved;
    let stored = saved;
    let storageAllowed = false;
    const hostCalls = [];
    globalThis.__cavettoCapabilityCall = (capability, action, payload) => {
      const data = JSON.parse(payload);
      hostCalls.push([capability, action, data]);
      if (capability !== "storage.app" || action !== "set" || data.key !== key || !storageAllowed) {
        return { status: "denied" };
      }
      stored = data.value;
      return { key, ok: true };
    };
    async function reconcile(read = readAdmissionResult) {
      let result;
      try {
        result = await read({ taskId: state.taskId, committedCursor: state.committedCursor });
      } catch {
        return "unknown";
      }
      if (!result.ok) return result.code;
      if (result.value === null) return;
      const { snapshot, cursor } = result.value;
      assert.equal(snapshot.id, state.taskId, "Receipt must belong to the original task");
      if (snapshot.status?.Failed === "UnknownOutcome") return "unknown";
      if (!snapshot.status?.Succeeded) return;
      const next = { ...state, committedCursor: cursor, count: state.count + 1 };
      if (storage.set(key, next).ok) state = next;
    }
    const readAs = (reply) => async (checkpoint) => {
      assert.deepEqual(checkpoint, before);
      return reply;
    };

    assert.equal(await reconcile(), "UNSUPPORTED_CAPABILITY");
    let requested;
    assert.equal(await reconcile(async (checkpoint) => {
      requested = checkpoint;
      throw Error("Connection lost");
    }), "unknown");
    assert.deepEqual(requested, before);
    const unknown = { ...terminal, snapshot: { id: saved.taskId, status: { Failed: "UnknownOutcome" } } };
    assert.equal(await reconcile(readAs({ ok: true, value: unknown })), "unknown");
    const otherTask = { ...terminal, snapshot: { ...terminal.snapshot, id: "00000000-0000-4000-8000-000000000002" } };
    await assert.rejects(reconcile(readAs({ ok: true, value: otherTask })), /Receipt must belong to the original task/);
    assert.deepEqual(hostCalls, []);
    assert.equal(state, saved);
    assert.equal(stored, saved);

    const readTerminal = readAs({ ok: true, value: terminal });
    await reconcile(readTerminal);
    assert.equal(state, saved);
    assert.equal(stored, saved);
    storageAllowed = true;
    await reconcile(readTerminal);
    const committed = { ...after, count: 1 };
    const write = ["storage.app", "set", { key, value: committed }];
    assert.deepEqual(stored, committed);
    assert.deepEqual(state, committed);
    state = structuredClone(stored);
    assert.equal(await reconcile(async (checkpoint) => {
      assert.deepEqual(checkpoint, after);
      return { ok: true, value: null };
    }), undefined);
    assert.deepEqual(state, committed);
    assert.deepEqual(hostCalls, [write, write], "Only the denied attempt and committed private write are allowed");
    // The dedicated reader is the only route to Core task results. Exercise
    // the packed SDK against the same wire format as the native delivery turn.
    const complete = {
      ...terminal,
      snapshot: { ...terminal.snapshot, revision: 132, completed: 7, total: 7 },
    };
    const reply = (value) => JSON.stringify({ ...before, value });
    const calls = [];
    let response = reply(complete);
    assert.equal(onAdmissionAvailable(() => {}).code, "UNSUPPORTED_CAPABILITY");
    globalThis.__cavettoReadAdmissionResult = (payload) => {
      calls.push(JSON.parse(payload));
      return response;
    };
    for (const invalid of [
      null, {}, { ...before, taskId: "invalid" }, { ...before, provider: "other" },
      { ...before, committedCursor: Array(32) },
      { ...before, committedCursor: Array(31).fill(1) },
      { ...before, committedCursor: Array(32).fill(-1) },
      { ...before, committedCursor: Array(32).fill(256) },
      { ...before, committedCursor: Array(32).fill(1.5) },
      { get taskId() { throw Error("unreadable"); }, committedCursor: before.committedCursor },
    ]) assert.equal((await readAdmissionResult(invalid)).code, "INVALID_ARGUMENT");
    assert.deepEqual(calls, []);
    assert.deepEqual(await readAdmissionResult(before), { ok: true, value: complete });
    assert.deepEqual(calls, [before]);
    const notice = { type: "task.result", taskId: before.taskId };
    const consumed = [];
    const listen = () => onAdmissionAvailable(taskId => {
      assert.equal(taskId, before.taskId);
      consumed.push(readAdmissionResult(before));
    });
    assert.equal(onAdmissionAvailable(null).code, "INVALID_ARGUMENT");
    globalThis.__cavettoAdmissionAvailable = () => false;
    assert.equal(listen().code, "UNSUPPORTED_CAPABILITY");
    delete globalThis.__cavettoAdmissionAvailable;
    const originalListener = listen();
    assert.equal(originalListener.ok, true);
    assert.equal(listen().code, "BUSY");
    const notify = globalThis.__cavettoAdmissionAvailable;
    for (const bad of [null, "task.result", { ...notice, taskId: "wrong" }, { ...notice, type: "other" },
      { ...notice, provider: "x" }, { type: "task.result", get taskId() { throw Error(); } }]) {
      assert.equal(notify(bad), false);
    }
    assert.deepEqual(consumed, []);
    assert.equal(notify(notice), true);
    assert.deepEqual(calls, [before, before]);
    assert.deepEqual(await consumed[0], { ok: true, value: complete });
    originalListener.dispose();
    assert.equal(notify(notice), false);
    const replacement = listen();
    assert.equal(replacement.ok, true);
    originalListener.dispose();
    assert.equal(notify(notice), true);
    assert.equal(consumed.length, 2);
    replacement.dispose();
    const throwing = onAdmissionAvailable(() => { throw Error("application unavailable"); });
    assert.equal(notify(notice), false);
    throwing.dispose();
    response = reply(null);
    assert.deepEqual(await readAdmissionResult(before), { ok: true, value: null });
    for (const status of ["Cancelled", { Failed: "Conflict" }, { Failed: "Io" }, { Failed: "UnknownOutcome" }]) {
      const failed = { ...complete, snapshot: { ...complete.snapshot, status } };
      response = reply(failed);
      assert.deepEqual(await readAdmissionResult(before), { ok: true, value: failed });
    }
    for (const invalid of [
      "bad JSON", null, "{}", JSON.stringify({ ...after, value: complete }),
      JSON.stringify({ ...before, taskId: otherTask.snapshot.id, value: null }),
      reply({ ...complete, cursor: before.committedCursor }),
      reply({ ...complete, cursor: [] }),
      reply({ ...complete, snapshot: { ...complete.snapshot, id: otherTask.snapshot.id } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, completed: 6 } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: "Running" } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: { Failed: "typo" } } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: {
        Succeeded: { ...complete.snapshot.status.Succeeded, name: "../outside.txt" },
      } } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: {
        Succeeded: { ...complete.snapshot.status.Succeeded, bytes: 1 },
      } } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: {
        Succeeded: { ...complete.snapshot.status.Succeeded, sha256: "no" },
      } } }),
      reply({ ...complete, authorization: "not data" }),
    ]) {
      response = invalid;
      assert.equal((await readAdmissionResult(before)).code, "READ_ERROR");
    }
    for (const code of ["DENIED", "UNSUPPORTED_CAPABILITY", "RESYNC_REQUIRED"]) {
      response = JSON.stringify({ code });
      assert.deepEqual(await readAdmissionResult(before), { ok: false, code });
    }
    globalThis.__cavettoReadAdmissionResult = () => { throw Error("private host error"); };
    assert.deepEqual(await readAdmissionResult(before), { ok: false, code: "READ_ERROR" });
    delete globalThis.__cavettoReadAdmissionResult;
    assert.equal((await readAdmissionResult(before)).code, "UNSUPPORTED_CAPABILITY");
    assert.deepEqual(hostCalls, [write, write]);
    assert.deepEqual(state, committed);
    delete globalThis.__cavettoCapabilityCall;
    assert.equal(clipboard.readText().code, "UNSUPPORTED_CAPABILITY");
    assert.equal(clipboard.writeText("x").code, "UNSUPPORTED_CAPABILITY");
    let writes = 0;
    globalThis.__cavettoCapabilityCall = (...args) => {
      assert.deepEqual(args, ["clipboard", "write", " 🌸 "]);
      ++writes;
      return { ok: true, bytes: 6 };
    };
    for (const bad of [null, {}, String.fromCharCode(0), String.fromCharCode(0xd800)]) {
      assert.equal(clipboard.writeText(bad).code, "INVALID_ARGUMENT");
    }
    assert.equal(writes, 0);
    assert.deepEqual(clipboard.writeText(" 🌸 "), { ok: true, bytes: 6 });
    assert.equal(writes, 1);
    globalThis.__cavettoCapabilityCall = (...args) => {
      assert.deepEqual(args, ["clipboard", "read"]);
      return { text: " 🌸 " };
    };
    assert.deepEqual(clipboard.readText(), { ok: true, text: " 🌸 " });
    globalThis.__cavettoCapabilityCall = () => ({ status: "denied", text: "discard" });
    assert.deepEqual(clipboard.readText(), { ok: false, code: "DENIED" });
    assert.deepEqual(clipboard.writeText("test"), { ok: false, code: "DENIED" });
    globalThis.__cavettoCapabilityCall = () => ({ status: "unavailable" });
    assert.equal(clipboard.readText().code, "UNAVAILABLE");
    delete globalThis.__cavettoCapabilityCall;
    const send = () => notifications.send({ title: "Reminder" });
    assert.equal(send().code, "UNSUPPORTED_CAPABILITY");
    let sends = 0;
    globalThis.__cavettoCapabilityCall = (id, action, payload) => {
      assert.deepEqual([id, action, JSON.parse(payload)], ["notifications", "send", { title: "Reminder" }]);
      return { ok: true, id: ++sends };
    };
    for (const bad of [null, {}, { title: " " }, { title: "🌸".repeat(65) }, { title: "t", body: "a".repeat(4097) },
                       { title: "t", body: null }, { title: "t", icon: "extra" }]) {
      assert.equal(notifications.send(bad).code, "INVALID_ARGUMENT");
    }
    assert.equal(sends, 0);
    assert.deepEqual(send(), { ok: true, id: 1 });
    globalThis.__cavettoCapabilityCall = () => ({ status: "denied" });
    assert.equal(send().code, "DENIED");
    globalThis.__cavettoCapabilityCall = () => ({ status: "rate_limited" });
    assert.equal(send().code, "RATE_LIMITED");
    globalThis.__cavettoCapabilityCall = () => ({ ok: true, id: 0 });
    assert.equal(send().code, "UNCONFIRMED");
    delete globalThis.__cavettoCapabilityCall;
    const pick = () => picker.pickText({ kind: "feed" });
    const failed = code => ({ ok: false, code });
    assert.deepEqual(await pick(), failed("UNSUPPORTED_CAPABILITY"));
    let opened = 0;
    globalThis.__cavettoCapabilityCall = (...args) => {
      assert.deepEqual(args, ["file.picker", "pickText", "feed"]);
      return { status: "pending", requestId: ++opened };
    };
    for (const bad of [
      null, {}, [], { kind: "text" }, { kind: "feed", path: "wrong" }, Object.create({ kind: "feed" }),
      { kind: "feed", [Symbol()]: true }, { get kind() { throw Error("invalid"); } },
    ]) assert.deepEqual(await picker.pickText(bad), failed("INVALID_ARGUMENT"));
    assert.equal(opened, 0);
    const first = pick();
    assert.deepEqual(await pick(), failed("BUSY"));
    assert.equal(opened, 1);
    const receive = (requestId, result) => globalThis.__cavettoReceive({ type: "file.picker", requestId, result });
    assert.equal(receive(2, { ok: true, text: "wrong" }), false);
    assert.equal(notify(notice), false);
    assert.equal(globalThis.__cavettoReceive(notice), false);
    assert.equal(receive(1, { ok: true, text: "chosen", path: "private" }), true);
    assert.deepEqual(await first, { ok: true, text: "chosen" });
    assert.equal(receive(1, { ok: true, text: "late" }), false);
    for (const bad of [null, { ok: true, text: 8 }, { ok: false, code: "other" },
                       { get ok() { throw Error("invalid"); } }]) {
      const pending = pick();
      assert.equal(receive(opened, bad), true);
      assert.deepEqual(await pending, failed("IO_ERROR"));
    }
    globalThis.__cavettoCapabilityCall = () => ({ status: "pending", requestId: 0 });
    assert.deepEqual(await pick(), failed("IO_ERROR"));
  `], { cwd: project, encoding: "utf8", timeout: 30_000 });
  if (test.error) throw test.error;
  assert.equal(test.status, 0, test.stderr);
}

function checkInitRecovery(sdk: string, init: string[]): void {
  const dist = path.join(project, "node_modules/@cavetto/sdk/dist");
  const cli = path.join(dist, "cli.mjs");
  const template = path.join(dist, "notes.tsx");
  const original = fs.readFileSync(template);
  const inject = path.join(scratch, "interrupt.mjs");
  // Limit fault injection to a child running the installed CLI in this scratch directory.
  fs.writeFileSync(inject, `
    import fs from "node:fs/promises";
    import path from "node:path";
    const { open, writeFile } = fs;
    const fault = process.env.CAVETTO_INIT_CASE;
    async function interrupt(file) {
      if (path.basename(file) !== "tsconfig.json") return;
      const base = path.dirname(file);
      if (fault === "edited") {
        await writeFile(path.join(base, "src/main.tsx"), "my changes");
        await writeFile(path.join(base, "draft.txt"), "my draft");
      }
      throw new Error("simulated init interruption");
    }
    fs.writeFile = async (file, ...args) => {
      await interrupt(file);
      return writeFile(file, ...args);
    };
    fs.open = async (file, ...args) => {
      if (fault !== "partial") await interrupt(file);
      const handle = await open(file, ...args);
      if (fault === "partial" && path.basename(file) === "tsconfig.json") {
        const write = handle.write.bind(handle);
        handle.write = (bytes, offset, length, position) => {
          if (offset) throw new Error("simulated init interruption");
          return write(bytes, offset, Math.min(length, 3), position);
        };
      }
      return handle;
    };
  `);
  const run = (name: string, expected?: RegExp, fault = "") => {
    const args = [...(fault ? ["--import", pathToFileURL(inject).href] : []), cli,
      ...init.map(value => value === "notes" ? name : value)];
    const child = spawnSync(process.execPath, args, {
      cwd: scratch, encoding: "utf8", timeout: 30_000,
      env: { ...process.env, CAVETTO_INIT_CASE: fault },
    });
    if (child.error) throw child.error;
    assert.equal(child.status, expected ? 1 : 0, child.stderr);
    if (expected) {
      assert.match(child.stderr, expected);
      assert.doesNotMatch(child.stdout, /Created /);
    }
  };
  const checkRetry = (name: string) => {
    const dir = path.join(scratch, name);
    assert(!fs.existsSync(dir), "Incomplete project blocks retry: " + name);
    run(name);
    assert.deepEqual(fs.readFileSync(path.join(dir, "src/main.tsx")), original);
    const pkg = JSON.parse(fs.readFileSync(path.join(dir, "package.json"), "utf8"));
    assert.equal(path.resolve(dir, pkg.dependencies["@cavetto/sdk"].slice(5)), sdk);
    for (const file of ["tsconfig.json", "cavetto.json", ".gitignore"]) {
      assert(fs.statSync(path.join(dir, file)).size > 0);
    }
  };
  for (const fault of ["partial", "late"]) {
    run(fault, /simulated init interruption/, fault);
    checkRetry(fault);
  }
  run("edited", /simulated init interruption/, "edited");
  const edited = path.join(scratch, "edited");
  assert.deepEqual(fs.readdirSync(edited).sort(), ["draft.txt", "src"]);
  assert.equal(fs.readFileSync(path.join(edited, "src/main.tsx"), "utf8"), "my changes");
  assert.equal(fs.readFileSync(path.join(edited, "draft.txt"), "utf8"), "my draft");
  fs.mkdirSync(path.join(scratch, "empty"));
  run("empty", /EEXIST/);
  assert.deepEqual(fs.readdirSync(path.join(scratch, "empty")), []);
  try {
    fs.unlinkSync(template);
    run("template", /ENOENT/);
    assert(!fs.existsSync(path.join(scratch, "template")));
    fs.writeFileSync(template, "");
    run("template", /empty.*template/i);
  } finally {
    fs.writeFileSync(template, original);
  }
  checkRetry("template");
}

try {
  const location = path.relative(root, scratch);
  assert(path.isAbsolute(location) || location.startsWith(".." + path.sep), "Use a temporary directory outside the repository");
  npm(root, ["pack", "--workspace=@cavetto/sdk", "--pack-destination=" + scratch]);
  const archives = fs.readdirSync(scratch).filter(name => name.endsWith(".tgz"));
  assert.equal(archives.length, 1);
  const sdk = path.join(scratch, archives[0] ?? "");
  const init = ["init", "notes", "--id=org.example.notes", "--name=我的笔记", "--sdk=" + sdk];
  npm(scratch, ["exec", "--yes", "--package=" + sdk, "--", "cavetto-app", ...init]);
  npm(project, ["install"]);
  checkCapabilityModules([]);
  checkCapabilityModules(["--conditions=development"]);
  assert(!fs.lstatSync(path.join(project, "node_modules/@cavetto/sdk")).isSymbolicLink());
  checkInitRecovery(sdk, init);
  const source = fs.readFileSync(main, "utf8");
  const readme = fs.readFileSync(path.join(project, "node_modules/@cavetto/sdk/README.md"), "utf8");
  const example = readme.match(/~~~tsx\n([\s\S]+?)\n~~~/)?.[1];
  assert(example, "Published SDK must include the public TSX example");
  const interactions = [...readme.matchAll(/~~~tsx\n([\s\S]+?)\n~~~/g)][1]?.[1];
  assert(interactions, "Published SDK must include the interactive draft editor");
  const preferences = [...readme.matchAll(/~~~tsx\n([\s\S]+?)\n~~~/g)][2]?.[1];
  assert(preferences, "Published SDK must include the preferences example");
  const plan = [...readme.matchAll(/~~~tsx\n([\s\S]+?)\n~~~/g)][3]?.[1];
  assert(plan, "Published SDK must include the calendar example");
  const excerpts = [...readme.matchAll(/~~~tsx\n([\s\S]+?)\n~~~/g)][4]?.[1];
  assert(excerpts, "Published SDK must include the excerpt example");
  const pickFeed = [...readme.matchAll(/~~~tsx\n([\s\S]+?)\n~~~/g)][6]?.[1];
  assert(pickFeed, "Published SDK must include the picker example");
  const sizeMenu = [...readme.matchAll(/~~~tsx\n([\s\S]+?)\n~~~/g)][5]?.[1];
  assert(sizeMenu, "Published SDK must include the context menu example");
  npm(project, ["exec", "--", "cavetto-app", ...init.map(arg => arg === "notes" ? "." : arg)], /EEXIST/);
  assert.equal(fs.readFileSync(main, "utf8"), source);

  const buildDebug = ["run", "build", "--", "--profile=debug"];
  npm(project, buildDebug);
  checkBundle(debug);
  await checkScene(debug);
  const original = digest(debug);
  fs.writeFileSync(main, source.replace('label="Save"', 'label="Keep"'));
  npm(project, buildDebug);
  checkBundle(debug);
  assert.notEqual(digest(debug), original, "same-size edit did not affect the bundle");
  const working = digest(debug);
  const sidecar = digest(debug + ".manifest.json");
  fs.writeFileSync(main, source.replace('label="Save"', 'size="wrong-size"'));
  npm(project, buildDebug, /TS2322/);
  assert.equal(digest(debug), working);
  assert.equal(digest(debug + ".manifest.json"), sidecar);

  fs.writeFileSync(main, example.replace('id="count" selectable', 'id="count" selectable="false"'));
  npm(project, buildDebug, /TS2322/);
  assert.equal(digest(debug), working);
  assert.equal(digest(debug + ".manifest.json"), sidecar);

  fs.writeFileSync(main, source);
  const valid = JSON.parse(fs.readFileSync(config, "utf8"));
  for (const invalid of [
    { id: "org..notes" }, { id: "org.-notes" }, { name: "\n" }, { version: 0 },
    { name: "\uFEFF\u200B \u200D\u2060" }, { name: "Notes\u2028admin" }, { name: "abc\u202Edef" },
    { permissions: ["storage.app", "storage.app"] }, { permissions: ["file.picker", "file.picker"] },
    { permissions: ["notifications", "notifications"] }, { permissions: ["clipboard", "clipboard"] },
    { permissions: ["file.read"] }, { permissions: ["file.picker", "storage.app", "file.picker"] },
    { installation: {} }, { permissions: ["network.http"] },
    { resourceReview: null }, { resourceReview: [1] }, { resourceReview: { version: 2 } },
    { resourceReview: { version: 1, url: "https://example.invalid/a" } },
  ]) {
    fs.writeFileSync(config, JSON.stringify({ ...valid, ...invalid }));
    npm(project, ["run", "build"], /cavetto-app: (Expected|cavetto.json)/);
    assert(!fs.existsSync(release));
  }
  const permissions = ["storage.app", "file.picker", "notifications", "clipboard"];
  fs.writeFileSync(config, JSON.stringify({ ...valid, permissions, resourceReview: { version: 1 } }));
  npm(project, buildDebug);
  const review = JSON.parse(fs.readFileSync(debug + ".manifest.json", "utf8"));
  assert.deepEqual(review.capabilities, permissions);
  assert.deepEqual(review.resourceReview, { version: 1 });

  const multilingualName = "دفتر · 👩🏽‍💻";
  fs.writeFileSync(config, JSON.stringify({ ...valid, name: multilingualName, permissions: [] }));
  fs.writeFileSync(main, example);
  npm(project, buildDebug);
  const multilingual = JSON.parse(fs.readFileSync(debug + ".manifest.json", "utf8"));
  assert.equal(multilingual.name, multilingualName);
  assert.deepEqual(multilingual.capabilities, []);
  const counter = await run(debug, undefined, "increment");
  assert.equal(counter.attribute("count", "selectable"), true);
  assert(counter.hasText("0"));
  await counter.click("increment");
  assert(counter.hasText("1"));

  fs.writeFileSync(main, interactions);
  npm(project, buildDebug);
  const draft = await run(debug, undefined, "draft");
  assert.equal(draft.attribute("clear", "disabled"), true);
  assert.equal(draft.attribute("draft", "theme"), "light");
  assert.equal(draft.attribute("lock", "minHeight"), 32);
  await draft.dispatch("draft", "focus");
  assert(draft.hasText("编辑中"));
  await draft.input("abc 中文");
  assert.equal(draft.attribute("clear", "disabled"), false);
  await draft.dispatch("draft", "blur");
  assert(draft.hasText("草稿"));
  await draft.click("lock");
  assert.equal(draft.attribute("draft", "readOnly"), true);
  await draft.input("must not be accepted");
  assert.equal(draft.attribute("draft", "value"), "abc 中文");
  await draft.click("lock");
  await draft.click("actions");
  assert.equal(draft.attribute("edit-menu", "role"), "menu");
  assert.equal(draft.attribute("upper", "role"), "menuitem");
  assert.equal(draft.attribute("upper", "color"), draft.attribute("edit-menu", "color"));
  assert.equal(draft.attribute("upper", "theme"), "light");
  assert(Number(draft.attribute("upper", "padding")) >= 8);
  await draft.click("upper");
  assert.equal(draft.attribute("draft", "value"), "ABC 中文");
  await draft.click("clear");
  assert.equal(draft.attribute("confirm", "role"), "alertdialog");
  assert.equal(draft.attribute("confirm", "color"), draft.attribute("draft", "color"));
  assert.equal(draft.attribute("confirm", "theme"), "light");
  assert.equal(draft.attribute("confirm", "dismissOnOutside"), false);
  assert.equal(draft.attribute("cancel", "autoFocus"), true);
  await draft.click("cancel");
  assert.equal(draft.attribute("draft", "value"), "ABC 中文");
  await draft.click("clear");
  await draft.click("delete");
  assert.equal(draft.attribute("draft", "value"), "");
  assert.equal(draft.attribute("clear", "disabled"), true);

  fs.writeFileSync(main, interactions.replace('const theme = "light"', 'const theme = "dark"'));
  npm(project, buildDebug);
  const dark = await run(debug, undefined, "draft");
  await dark.input("example");
  await dark.click("clear");
  assert.equal(dark.attribute("confirm", "theme"), "dark");
  assert.notEqual(dark.attribute("draft", "color"), draft.attribute("draft", "color"));
  assert.equal(dark.attribute("confirm", "color"), dark.attribute("draft", "color"));
  assert.notEqual(dark.attribute("confirm", "background"), draft.attribute("confirm", "background"));

  fs.writeFileSync(main, preferences);
  npm(project, buildDebug);
  const choices = await run(debug, undefined, "layout");
  assert.equal(choices.attribute("layout", "role"), "radiogroup");
  assert.equal(choices.attribute("layout-page", "checked"), true);
  assert.equal(choices.attribute("layout-book", "disabled"), true);
  await choices.click("layout-book");
  assert.equal(choices.attribute("layout-page", "checked"), true);
  await choices.click("layout-line");
  assert.equal(choices.attribute("layout-page", "checked"), false);
  assert.equal(choices.attribute("layout-line", "checked"), true);
  assert.equal(choices.attribute("picker-trigger", "expanded"), false);
  assert.equal(choices.attribute("picker-trigger", "name"), "切换布局");
  const initialOwners = choices.ownerCount();
  await choices.click("picker-trigger");
  assert.equal(choices.attribute("picker-trigger", "expanded"), true);
  assert.equal(choices.attribute("picker-listbox", "role"), "listbox");
  assert.equal(choices.attribute("picker-option-page", "role"), "option");
  const menuPath = ["Button", "For", "Show", "OverlaySurface", "DropdownMenu", "Select"];
  assert.deepEqual(choices.ownerChain("picker-option-page", "picker"), menuPath);
  assert.equal(choices.attribute("picker-option-line", "selected"), true);
  await choices.click("picker-option-book");
  assert.equal(choices.attribute("picker-trigger", "expanded"), true);
  await choices.dispatch("picker-listbox", "dismiss");
  assert.equal(choices.owner("picker-option-page"), undefined);
  assert.equal(choices.ownerCount(), initialOwners, "Disposed menu retained ownership records");
  assert.equal(choices.attribute("picker-trigger", "expanded"), false);
  assert.equal(choices.attribute("layout-line", "checked"), true);
  await choices.click("picker-trigger");
  assert.deepEqual(choices.ownerChain("picker-option-page", "picker"), menuPath);
  await choices.click("picker-option-page");
  assert.equal(choices.attribute("picker-trigger", "expanded"), false);
  assert.equal(choices.attribute("layout-page", "checked"), true);
  assert.equal(choices.attribute("zoom", "role"), "slider");
  assert.equal(choices.attribute("zoom", "value"), 1);
  await choices.click("zoom-inc");
  assert.equal(choices.attribute("zoom", "value"), 1.1);
  await choices.dispatch("zoom", "change", 1.55);
  assert.equal(choices.attribute("zoom", "value"), 1.55);
  assert.equal(choices.attribute("zoom-inc", "disabled"), true);
  await choices.click("zoom-dec");
  assert.equal(choices.attribute("zoom", "value"), 1.5);
  assert.equal(choices.attribute("preview", "fontSize"), 24);
  for (const bad of [null, "1.2", 4, -4, Number.NaN]) {
    await choices.dispatch("zoom", "change", bad);
    assert.equal(choices.attribute("zoom", "value"), 1.5);
  }
  await choices.dispatch("zoom", "change", 0.8);
  assert.equal(choices.attribute("zoom-dec", "disabled"), true);
  assert.equal(choices.attribute("section-preview", "selected"), true);
  const previewOwner = choices.owner("preview");
  assert(previewOwner);
  await choices.click("section-notes");
  assert.equal(choices.owner("preview"), undefined);
  assert.equal(choices.attribute("section-notes", "selected"), true);
  assert.equal(choices.attribute("section-preview", "selected"), false);
  await choices.click("section-preview");
  assert.equal(choices.owner("preview"), previewOwner);
  await choices.dispatch("zoom", "change", 1);
  assert.equal(choices.attribute("section-preview", "selected"), true);
  assert.equal(choices.attribute("preview", "fontSize"), 16);
  assert.equal(choices.instanceCount("preview"), 1, "Do not recreate panel JSX while reading Tabs.items");

  // Keep the decorative caret out of the trigger's accessible name.
  fs.writeFileSync(main, `
    import { mount } from "@cavetto/sdk";
    import { Combobox, Select } from "@cavetto/sdk/ui";
    import { createSignal } from "solid-js";
    function Choices() {
      const options = [{ value: "page", label: "整页" }, { value: "line", label: "单栏" }];
      const [layout, setLayout] = createSignal("page");
      const [available, setAvailable] = createSignal(options);
      return <column>
        <Select id="direct" options={options} placeholder="选择布局" onChange={setLayout} />
        <Combobox id="filter" options={available()} value={layout()} placeholder="筛选布局" />
        <Select id="named" name="切换布局" options={available()} value={layout()} />
        <button id="hide" onClick={() => setAvailable(options.slice(0, 1))}>隐藏单栏</button>
        <button id="restore" onClick={() => setAvailable([{ value: "line", label: "单列" }])}>恢复单栏</button>
      </column>;
    }
    mount(Choices);
  `);
  npm(project, buildDebug);
  const selectors = await run(debug, undefined, "direct");
  assert.equal(selectors.attribute("direct-trigger", "name"), "选择布局");
  assert.equal(selectors.attribute("filter-select-trigger", "name"), "整页");
  assert(selectors.hasText("整页 ⌄"));
  await selectors.click("direct-trigger");
  await selectors.click("direct-option-line");
  assert.equal(selectors.attribute("direct-trigger", "name"), "单栏");
  assert.equal(selectors.attribute("direct-trigger", "expanded"), false);
  assert.equal(selectors.attribute("filter-select-trigger", "name"), "单栏");
  await selectors.click("hide");
  assert.equal(selectors.attribute("filter-select-trigger", "name"), "筛选布局");
  assert(selectors.hasText("筛选布局 ⌄"));
  await selectors.click("restore");
  assert.equal(selectors.attribute("filter-select-trigger", "name"), "单列");
  assert(selectors.hasText("单列 ⌄"));
  assert.equal(selectors.attribute("named-trigger", "name"), "切换布局");

  fs.writeFileSync(main, plan);
  npm(project, buildDebug);
  const dates = await run(debug, undefined, "daily-pages");
  const bar = () => (dates.attribute("daily-pages", "paintCommands") as { h: number }[])[4]?.h;
  assert.equal(bar(), 104);
  assert.equal(dates.attribute("reading-month-day-26", "selected"), true);
  assert.equal(dates.attribute("reading-month-day-27", "disabled"), true);
  assert.equal(dates.instanceCount("reading-month-day-30"), 0);
  await dates.click("reading-month-day-27");
  assert.equal(dates.attribute("choose-date", "label"), "2024-02-26");
  await dates.click("reading-month-day-29");
  assert.equal(dates.attribute("choose-date", "label"), "2024-02-29");
  assert.equal(bar(), 116);
  assert.equal(dates.instanceCount("reading-rhythm"), 0);
  await dates.click("daily-pages");
  assert.equal(dates.attribute("toggle-rhythm", "expanded"), true);
  assert(dates.owner("reading-rhythm"));
  const rhythm = () => dates.attribute("reading-rhythm", "paintCommands") as { kind: string; text?: string }[];
  assert.equal(rhythm().find(command => command.kind === "text")?.text, "本月目标 116 页");
  assert.equal(dates.instanceCount("reading-month-day-29"), 1, "Selection remounted the focused date");
  await dates.click("reading-month-next");
  assert.equal(dates.attribute("reading-month-day-31", "name"), "2024-03-31");
  assert.equal(dates.attribute("reading-month-day-29", "selected"), false);
  await dates.click("reading-month-prev");
  await dates.click("reading-month-prev");
  await dates.click("reading-month-prev");
  assert.equal(dates.attribute("reading-month-day-31", "name"), "2023-12-31");
  assert.equal(dates.attribute("choose-date", "label"), "2024-02-29");
  await dates.click("choose-date");
  await dates.click("choose-date-calendar-next");
  await dates.click("choose-date-cancel");
  assert.equal(dates.attribute("choose-date", "label"), "2024-02-29");
  assert.equal(dates.owner("choose-date-calendar-day-1"), undefined);
  await dates.click("choose-date");
  assert.equal(dates.attribute("choose-date-calendar-day-29", "selected"), true);
  await dates.click("choose-date-calendar-next");
  await dates.click("choose-date-calendar-day-1");
  assert.equal(dates.attribute("choose-date", "label"), "2024-03-01");
  assert.equal(dates.attribute("reading-month-day-1", "selected"), true);
  assert.equal(bar(), 4);
  assert.equal(rhythm().find(command => command.kind === "text")?.text, "本月目标 4 页");
  await dates.click("toggle-rhythm");
  assert.equal(dates.attribute("toggle-rhythm", "expanded"), false);
  assert.equal(dates.owner("reading-rhythm"), undefined);

  fs.writeFileSync(main, excerpts);
  npm(project, buildDebug);
  const reading = await run(debug, undefined, "excerpt");
  assert.equal(reading.attribute("excerpt", "selectable"), true);
  assert.equal(reading.attribute("read-more", "role"), "link");
  assert.equal(reading.attribute("pages-prev", "disabled"), true);
  assert.equal(reading.attribute("books-prev", "disabled"), true);
  assert.deepEqual(reading.ownerChain("excerpt", "excerpt"), ["Typography"]);
  assert.deepEqual(reading.ownerChain("reading-guide", "reading-guide"), ["column"]);
  const firstTitle = reading.owner("title-0");
  assert(firstTitle);
  await reading.click("pages-next");
  assert(reading.hasText("水滴落进茶杯。"));
  await reading.click("pages-next");
  assert.equal(reading.attribute("pages-next", "disabled"), true);
  await reading.click("books-next");
  assert.equal(reading.attribute("pages-prev", "disabled"), true);
  assert.equal(reading.attribute("books-next", "disabled"), true);
  assert.equal(reading.owner("title-0"), undefined);
  assert(reading.owner("title-1"));
  await reading.click("books-prev");
  assert.equal(reading.owner("title-0"), firstTitle);
  assert.equal(reading.instanceCount("title-0"), 1);
  await reading.click("read-more");
  assert.equal(reading.attribute("full-text", "role"), "dialog");
  await reading.click("back");
  assert.equal(reading.owner("full-text"), undefined);

  fs.writeFileSync(main, sizeMenu);
  npm(project, buildDebug);
  const sizes = await run(debug, undefined, "font-toggle");
  await sizes.click("font-toggle");
  assert.equal(sizes.attribute("reading-size", "fontSize"), 20);
  await sizes.dispatch("font-toggle", "contextmenu");
  assert.equal(sizes.attribute("reading-size", "fontSize"), 20);
  assert.equal(sizes.attribute("font-menu", "anchorRef"), "font-toggle");
  await sizes.click("small");
  assert.equal(sizes.attribute("reading-size", "fontSize"), 14);
  assert.equal(sizes.owner("font-menu"), undefined);
  await sizes.click("font-more");
  assert.equal(sizes.attribute("font-menu", "anchorRef"), "font-more");
  await sizes.click("normal");
  assert.equal(sizes.attribute("reading-size", "fontSize"), 16);

  const note = readme.match(/## 粘贴与复制纯文本[\s\S]+?~~~tsx\n([\s\S]+?)\n~~~/)?.[1];
  assert(note, "Published SDK must include the clipboard example");
  fs.writeFileSync(main, note);
  fs.writeFileSync(config, JSON.stringify({ ...valid, permissions: ["clipboard"] }));
  npm(project, buildDebug);
  assert.deepEqual(JSON.parse(fs.readFileSync(debug + ".manifest.json", "utf8")).capabilities, ["clipboard"]);
  const noteWrites: string[] = [];
  let allowNoteCopy = true;
  const clipboardNote = await run(debug, (capability, action, text) => {
    assert.deepEqual([capability, action], ["clipboard", "write"]);
    noteWrites.push(text);
    return allowNoteCopy ? { ok: true, bytes: Buffer.byteLength(text) } : { status: "denied" };
  }, "note");
  assert.deepEqual(noteWrites, []);
  assert.equal(clipboardNote.instanceCount("clipboard-receipt"), 0);
  assert.equal(clipboardNote.instanceCount("note-copy"), 1);
  await clipboardNote.click("note-copy");
  assert.deepEqual(noteWrites, ["Draft note"]);
  assert(clipboardNote.hasText("Copied") && clipboardNote.hasText("Succeeded"));
  const receiptToggle = "clipboard-receipt-span-copy-toggle";
  await clipboardNote.click(receiptToggle);
  assert.equal(clipboardNote.attribute(receiptToggle, "expanded"), true);
  assert(clipboardNote.hasText("10 UTF-8 bytes written"));

  allowNoteCopy = false;
  await clipboardNote.click("note-copy");
  assert(clipboardNote.hasText("Copy failed") && clipboardNote.hasText("Failed"));
  await clipboardNote.click(receiptToggle);
  assert(clipboardNote.hasText("DENIED"));
  assert.deepEqual(noteWrites, ["Draft note", "Draft note"]);

  const reminder = readme.match(/## 发送 Linux 桌面通知[\s\S]+?~~~tsx\n([\s\S]+?)\n~~~/)?.[1];
  assert(reminder, "Published SDK must include the desktop reminder example");
  fs.writeFileSync(main, reminder);
  fs.writeFileSync(config, JSON.stringify({ ...valid, permissions: ["notifications"] }));
  npm(project, buildDebug);
  assert.deepEqual(JSON.parse(fs.readFileSync(debug + ".manifest.json", "utf8")).capabilities, ["notifications"]);

  fs.writeFileSync(main, pickFeed);
  for (const permissions of [
    ["clipboard"], ["clipboard", "notifications", "file.picker", "storage.app"],
    ["notifications", "file.picker", "storage.app"],
    ["file.picker"], ["storage.app", "file.picker"], ["file.picker", "storage.app"],
  ]) {
    fs.writeFileSync(config, JSON.stringify({ ...valid, permissions }));
    npm(project, buildDebug);
    assert.deepEqual(JSON.parse(fs.readFileSync(debug + ".manifest.json", "utf8")).capabilities, permissions);
  }
  const unsupportedPicker = await run(debug, undefined, "pick-feed");
  await unsupportedPicker.click("pick-feed");
  assert(unsupportedPicker.hasText("UNSUPPORTED_CAPABILITY"));
  const deniedPicker = await run(debug, () => ({ status: "denied" }), "pick-feed");
  await deniedPicker.click("pick-feed");
  assert(deniedPicker.hasText("DENIED"));
  let next = 0;
  const opener = await run(debug, (capability, action, kind) => {
    assert.deepEqual([capability, action, kind], ["file.picker", "pickText", "feed"]);
    return { status: "pending", requestId: ++next };
  }, "pick-feed");
  assert.equal(next, 0);
  await opener.click("pick-feed");
  assert.equal(next, 1);
  assert(opener.hasText("Choosing"));
  assert.equal(opener.attribute("pick-feed", "disabled"), true);
  assert.equal(opener.attribute("pick-feed", "busy"), true);
  await opener.click("pick-feed");
  assert.equal(next, 1, "do not start a second request while loading");
  const result = { ok: true, text: "茶🎉\r\n花" };
  assert.equal(await opener.receive({ type: "file.picker", requestId: 2, result }), false);
  assert.equal(await opener.receive({ type: "other", requestId: 1, result }), false);
  assert.equal(await opener.receive({ type: "file.picker", requestId: 1, result }), true);
  assert(opener.hasText("Selected"));
  assert.equal(opener.attribute("pick-feed", "busy"), false);
  assert.equal(opener.attribute("pick-feed", "disabled"), false);
  assert(opener.hasText("5 个字符 · 2 行"));
  assert.equal(await opener.receive({ type: "file.picker", requestId: 1, result }), false);
  for (const code of ["CANCELLED", "TOO_LARGE", "INVALID_ENCODING", "INVALID_CONTENT", "TIMEOUT", "DENIED", "INVALID_FILE", "IO_ERROR", "BUSY", "UNSUPPORTED_CAPABILITY", "unexpected"]) {
    await opener.click("pick-feed");
    assert.equal(await opener.receive({ type: "file.picker", requestId: next, result: { ok: false, code } }), true);
    assert(opener.hasText(code === "unexpected" ? "IO_ERROR" : code), "missing picker error " + code);
  }

  fs.writeFileSync(main, source);
  fs.writeFileSync(config, JSON.stringify(valid));
  npm(project, ["run", "build"]);
  checkBundle(release);
  await checkScene(release);
  // Compile the real consumer using the packed SDK, with no workspace imports.
  fs.copyFileSync(path.join(root, "tools/e2e/admission-consumer.ts"), main);
  npm(project, ["run", "build"]);
  checkBundle(release);
  const destination = process.env.CAVETTO_TEST_ADMISSION_SDK;
  if (destination) fs.copyFileSync(release, destination, fs.constants.COPYFILE_EXCL);
  console.log("APP_SDK_ARCHIVE_PASS: init, install, debug maps, release, type errors, metadata, VM Scene + storage stub, draft, preferences, calendar, excerpt, context menu and picker guides");
} finally {
  fs.rmSync(scratch, { recursive: true, force: true });
}
