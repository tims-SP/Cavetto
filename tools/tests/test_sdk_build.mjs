import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { buildApplication, workspaceRenderer } from "../app-build.mjs";
import { verifySdkPackage } from "../sdk-package-contract.mjs";

async function sdkPackage(t) {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "cavetto-sdk-pack-"));
  t.after(() => fs.rm(dir, { force: true, recursive: true }));
  const manifest = {
    files: ["dist"],
    bin: { "cavetto-app": "dist/cli.mjs" },
    exports: {
      "./jsx-dev-runtime": {
        types: "./dist/renderer.d.ts",
        development: "./dist/debug.js",
        default: "./dist/renderer.js",
      },
    },
  };
  const writeManifest = () => fs.writeFile(path.join(dir, "package.json"), JSON.stringify(manifest));
  await fs.mkdir(path.join(dir, "dist"));
  for (const file of ["cli.mjs", "notes.tsx", "renderer.d.ts", "renderer.js", "debug.js"]) {
    await fs.writeFile(path.join(dir, "dist", file), "export {};\n");
  }
  await writeManifest();
  return { dir, manifest, writeManifest };
}

test("SDK package rejects a missing conditional export before publication", async t => {
  const { dir, manifest, writeManifest } = await sdkPackage(t);
  await verifySdkPackage(dir);
  manifest.exports["./jsx-dev-runtime"].types = "./dist/missing.d.ts";
  await writeManifest();
  await assert.rejects(verifySdkPackage(dir), /exports.*jsx-dev-runtime.*types.*missing[.]d[.]ts/);
});

test("SDK package rejects an export target without its package-relative prefix", async t => {
  const { dir, manifest, writeManifest } = await sdkPackage(t);
  manifest.exports["./jsx-dev-runtime"].development = "dist/debug.js";
  await writeManifest();
  await assert.rejects(verifySdkPackage(dir), /exports.*development.*package-relative.*dist\/debug[.]js/);
});

test("SDK package rejects a CLI entry that would be absent from the archive", async t => {
  const { dir, manifest, writeManifest } = await sdkPackage(t);
  manifest.bin["cavetto-app"] = "dist/missing.mjs";
  await writeManifest();
  await assert.rejects(verifySdkPackage(dir), /bin.*cavetto-app.*missing[.]mjs/);
});


test("workspace JSX keeps an absolute renderer import across Windows drives", () => {
  const root = "D:\\a\\Cavetto\\Cavetto";
  const renderer = file => workspaceRenderer(file, root, path.win32);
  assert.equal(renderer("C:\\Temp\\Cavetto 编译\\guide.tsx"), "D:/a/Cavetto/Cavetto/renderers/solid.js");
  assert.equal(renderer(path.win32.join(root, "src/guide.tsx")), "../renderers/solid.js");
  assert.equal(renderer(path.win32.join(root, "guide.tsx")), "./renderers/solid.js");
  assert.equal(renderer(path.win32.join(root, "apps/solid/App.tsx")), "./solid-renderer.js");
});

async function project(t) {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "Cavetto 编译 "));
  t.after(() => fs.rm(dir, { force: true, recursive: true }));
  const entry = path.join(dir, "src.js");
  const output = path.join(dir, "dist/app.debug.js");
  const map = output + ".map";
  const manifest = output + ".manifest.json";
  const build = () => buildApplication({ entry, output, artifactId: "org.example.notes", framework: "solid", profile: "debug" });
  await fs.writeFile(entry, 'console.log("version one");');
  return { entry, output, map, manifest, build, dist: path.dirname(output) };
}

test("TSX keeps value import initialization but erases explicit type imports", async t => {
  const vm = await import("node:vm");
  const { dist } = await project(t);
  const dir = path.dirname(dist);
  const entry = path.join(dir, "main.tsx");
  await fs.writeFile(path.join(dir, "register.ts"),
    'export const marker = 1; Reflect.set(globalThis, "registered", true);');
  await fs.writeFile(path.join(dir, "types.ts"),
    'export type Count = number; throw new Error("type import executed");');
  await fs.writeFile(entry, [
    'import { marker } from "./register";',
    'import type { Count } from "./types";',
    'const value: typeof marker & Count = 1;',
    'Reflect.set(globalThis, "value", value);',
  ].join("\n"));
  for (const profile of ["debug", "release"]) {
    const output = path.join(dist, profile + ".js");
    await buildApplication({ entry, output, artifactId: "imports", framework: "solid", profile });
    const host = {};
    vm.runInNewContext(await fs.readFile(output, "utf8"), host);
    assert.equal(host.registered, true, profile);
    assert.equal(host.value, 1);
    const { modules } = JSON.parse(await fs.readFile(output + ".manifest.json", "utf8"));
    assert.deepEqual(modules.map(m => path.basename(m.module_id)).sort(), ["main.tsx", "register.ts"]);
  }
});

test("a Node loader can transform a module while preserving its input digest", async t => {
  const { entry, output, manifest } = await project(t);
  const original = await fs.readFile(entry, "utf8");
  await buildApplication({
    entry, output, artifactId: "books", framework: "solid", profile: "debug",
    node: {
      banner: {},
      plugin: () => ({ name: "builtins", setup() {} }),
      loader: record => ({
        name: "fixture-loader",
        setup(builder) {
          builder.onLoad({ filter: /src[.]js$/ }, async args => {
            const source = await fs.readFile(args.path, "utf8");
            record(args.path, source);
            return { contents: source.replace("version one", "loader output") };
          });
        },
      }),
    },
  });
  assert.match(await fs.readFile(output, "utf8"), /loader output/);
  const { modules } = JSON.parse(await fs.readFile(manifest, "utf8"));
  assert.equal(modules.length, 1);
  assert.equal(modules[0].digest, createHash("sha256").update(original).digest("hex"));
});

test("a rejected manifest restores all previous outputs, including the separate source map", async t => {
  const { entry, output, map, manifest, build, dist } = await project(t);
  await build();
  const files = [output, map, manifest];
  const snapshot = () => Promise.all(files.map(file => fs.readFile(file, "utf8")));
  const before = await snapshot();
  await fs.writeFile(entry, 'console.log("version two");');
  const rename = fs.rename;
  const fault = t.mock.method(fs, "rename", async (from, to) => {
    if (to === manifest) throw new Error("manifest commit failed");
    return rename(from, to);
  });
  await assert.rejects(build(), /manifest commit failed/);
  fault.mock.restore();
  assert.deepEqual(await snapshot(), before);
  assert.deepEqual((await fs.readdir(dist)).sort(), files.map(file => path.basename(file)).sort());
  await build();
  const after = await snapshot();
  for (let i = 0; i < before.length; i++) assert.notEqual(after[i], before[i]);
});

test("a partial first build cannot leave a new bundle without a manifest", async t => {
  const { build, manifest, dist } = await project(t);
  const rename = fs.rename;
  t.mock.method(fs, "rename", async (from, to) => {
    if (to === manifest) throw new Error("first commit failed");
    return rename(from, to);
  });
  await assert.rejects(build(), /first commit failed/);
  assert.deepEqual(await fs.readdir(dist), []);
});

test("an existing directory at an output path is preserved and leaves other files untouched", async t => {
  const { build, manifest, dist } = await project(t);
  await fs.mkdir(manifest, { recursive: true });
  await fs.writeFile(path.join(manifest, "notes"), "owned by user");
  await assert.rejects(build());
  assert.equal(await fs.readFile(path.join(manifest, "notes"), "utf8"), "owned by user");
  assert.deepEqual(await fs.readdir(dist), [path.basename(manifest)]);
});

test("a second failure during rollback preserves the recovery copies", async t => {
  const { entry, output, map, manifest, build, dist } = await project(t);
  await build();
  const before = await fs.readFile(output, "utf8");
  const originalMap = await fs.readFile(map, "utf8");
  await fs.writeFile(entry, 'console.log("version two");');
  const rename = fs.rename;
  t.mock.method(fs, "rename", async (from, to) => {
    if (to === manifest) throw new Error("commit failed");
    if (to === output && path.basename(from).startsWith("before-")) throw new Error("restore failed");
    return rename(from, to);
  });
  await assert.rejects(build(), error =>
    error instanceof AggregateError && error.errors.length === 2 && error.message.includes("Recovery files remain"));
  assert.equal(await fs.readFile(map, "utf8"), originalMap, "other files must still be restored");
  const recovery = (await fs.readdir(dist)).filter(file => file.startsWith(".cavetto-"));
  assert.equal(recovery.length, 1);
  const backup = path.join(dist, recovery[0]);
  const stored = await Promise.all((await fs.readdir(backup)).map(file => fs.readFile(path.join(backup, file), "utf8")));
  assert(stored.includes(before));
});

test("intrinsic JSX keeps its precise source without changing component owners or release operations", async t => {
  const { SourceMap } = await import("node:module");
  const vm = await import("node:vm");
  const { dist } = await project(t);
  const entry = path.join(path.dirname(dist), "guide.tsx");
  await fs.symlink(path.resolve("node_modules"), path.join(path.dirname(dist), "node_modules"), "junction");
  const source = [
    'import { createContext, Show, useContext } from "solid-js";',
    'import { mount } from ' + JSON.stringify(path.resolve("packages/cavetto-sdk/src/index.ts")) + ';',
    'import { createElement as manual } from ' + JSON.stringify(path.resolve("renderers/solid.ts")) + ';',
    'function Nested() { return <label id="nested">Component</label>; }',
    'Object.defineProperty(Nested, "id", { get() { throw Error("do not read component getters"); } });',
    'const Theme = createContext();',
    'function Leaf() { return <label id={useContext(Theme)}>Context</label>; }',
    'function Group() { return <Theme value="leaf"><panel id="group"><Leaf /></panel></Theme>; }',
    'function Root() {',
    '  const props = { id: "spread" };',
    '  const count = 7;',
    '  const plain = manual("label", {id: "manual"});',
    '  return <column id="root">',
    '    <Nested />',
    '    <panel><Show when={true}><column id="outer"><Group /></column></Show></panel>',
    '    <label id="single">Before {count} after</label><label {...props}>Spread</label>',
    '    {plain}',
    '  </column>;',
    '}',
    'mount(Root);',
  ].join("\n");
  await fs.writeFile(entry, source);
  const outputs = {};
  for (const profile of ["release", "debug"]) {
    const output = path.join(dist, profile + ".js");
    await buildApplication({ entry, output, artifactId: "guide", framework: "solid", profile });
    outputs[profile] = await fs.readFile(output, "utf8");
  }
  function execute(script, stack = true) {
    const ops = [], ids = new Map();
    const host = vm.createContext({ console, queueMicrotask, performance, setTimeout, clearTimeout,
      cavettoEmit(raw) {
        for (const op of JSON.parse(raw)) {
          ops.push(op);
          if (op[0] === "attr" && op[2] === "id") ids.set(op[3], op[1]);
        }
      },
    });
    if (!stack) vm.runInContext("Error.stackTraceLimit = 0", host);
    vm.runInContext(script, host, { filename: "guide.js", timeout: 10_000 });
    host.__cavettoTick();
    const own = host.__cavettoDevOwnership;
    function owner(id) {
      assert(ids.has(id), "missing control " + id);
      return own.instances[own.nodeToInstance[ids.get(id)]];
    }
    return { ops, owner, own };
  }
  const dev = execute(outputs.debug);
  const production = execute(outputs.release);
  assert.deepEqual(dev.ops, production.ops);
  assert.equal(production.own, undefined);
  assert(!/__cavetto(?:Read)?DevOwnership|generated_column|sourceMappingURL|guide\.tsx/.test(outputs.release));
  for (const script of Object.values(outputs)) {
    assert(!/cavetto(?:\0|\\x00|\\u0000)\d/.test(script), "compiler tag leaked into output");
  }
  const map = new SourceMap(JSON.parse(await fs.readFile(path.join(dist, "debug.js.map"), "utf8")));
  for (const [id, name, tag] of [
    ["root", "column", '<column id="root"'],
    ["single", "label", '<label id="single"'],
    ["spread", "label", "<label {...props}"],
    ["nested", "Nested", "<Nested />"],
    ["leaf", "Leaf", "<Leaf />"],
  ]) {
    const item = dev.owner(id);
    assert(item, "missing owner " + id);
    assert.equal(item.component_name, name);
    const loc = map.findEntry(item.generated_line - 1, item.generated_column);
    assert.equal(path.basename(loc.originalSource), "guide.tsx");
    const line = source.split("\n")[loc.originalLine];
    assert(line.includes(tag), "incorrect JSX line for " + id + ": " + line);
    assert.equal(loc.originalColumn, line.indexOf(tag) + 1, id);
  }
  // The lazy provider runs after Group returns, while Show is still reading.
  const parent = item => dev.own.instances[item.parent_instance_id];
  const provider = dev.owner("group");
  assert.equal(parent(dev.owner("leaf")), provider);
  assert.ok(parent(provider), "the outer Show must not swallow the provider's parent");
  assert.equal(parent(provider).component_name, "Group");
  assert.equal(parent(parent(provider)), dev.owner("outer"));
  assert.equal(dev.owner("outer").component_name, "Show");
  assert.equal(dev.owner("single").node_ids.length, 1, "anonymous fragments must not gain an owner");
  assert.equal(dev.owner("manual"), undefined);
  assert.equal(execute(outputs.debug, false).owner("single"), undefined, "do not guess without a stack");
});

test("a loading button restores its interpolated children and keeps responding", async t => {
  const vm = await import("node:vm");
  const { dist } = await project(t);
  const dir = path.dirname(dist);
  const entry = path.join(dir, "progress.tsx");
  // The external fixture must use the same Solid instance as the renderer.
  await fs.symlink(path.resolve("node_modules"), path.join(dir, "node_modules"), "junction");
  await fs.writeFile(entry, [
    'import { createSignal } from "solid-js";',
    'import { mount } from ' + JSON.stringify(path.resolve("packages/cavetto-sdk/src/index.ts")) + ';',
    'import { Button } from ' + JSON.stringify(path.resolve("packages/ui-kit/solid/base.tsx")) + ';',
    'import { getRoot, getText } from ' + JSON.stringify(path.resolve("shared/scene.js")) + ';',
    'mount(() => {',
    '  const [value, setValue] = createSignal(65);',
    '  const [busy, setBusy] = createSignal(false);',
    '  Object.assign(globalThis, { setValue, finish: () => setBusy(false),',
    '    button: () => getRoot().children[0], text: () => getText(getRoot()) });',
    '  return <Button id="save" name="保存进度" loading={busy()} loadingLabel="保存中"',
    '    onClick={() => setBusy(true)}>保存{" "}{value()}%</Button>;',
    '});',
  ].join("\n"));
  for (const profile of ["debug", "release"]) {
    const output = path.join(dist, profile + ".js");
    await buildApplication({ entry, output, artifactId: "progress", framework: "solid", profile });
    const host = vm.createContext({ console, queueMicrotask, performance, setTimeout, clearTimeout });
    vm.runInContext(await fs.readFile(output, "utf8"), host);
    host.__cavettoTick();
    const button = host.button();
    const click = () => host.__cavettoDispatchEvent({ publicId: "save", targetNodeId: button.id, eventType: "click" });
    assert.equal(host.text(), "保存 65%");
    for (const value of [75, 0]) {
      assert.equal(click(), true);
      host.__cavettoTick();
      assert.equal(button.attrs.disabled, true);
      assert.equal(click(), false);
      host.setValue(value);
      host.__cavettoTick();
      assert.equal(host.text(), "保存中");
      host.finish();
      host.__cavettoTick();
      assert.equal(host.button(), button);
      assert.equal(button.attrs.disabled, false);
      assert.equal(button.attrs.name, "保存进度");
      assert.equal(host.text(), "保存 " + value + "%");
    }
    host.setValue(100);
    host.__cavettoTick();
    assert.equal(host.text(), "保存 100%");
  }
});

test("Scene interventions are debug-only while both profiles can save and retry", async t => {
  const vm = await import("node:vm");
  const { dist } = await project(t);
  const hooks = [
    "__cavettoHmr", "__cavettoHmrApply", "__cavettoReadProviders", "__cavettoEditProvider",
    "__cavettoDispatchStoreAction", "__cavettoHostOverrides", "__cavettoInstallHostOverride",
    "__cavettoRemoveHostOverride", "__cavettoSetDependencyBridge", "__cavettoTakeDependencyCalls",
    "__cavettoResolveDependencyCall", "__cavettoRejectDependencyCalls",
  ];
  for (const profile of ["release", "debug"]) {
    const output = path.join(dist, profile + ".js");
    await buildApplication({
      entry: "apps/settings-redux/main.tsx", artifactId: "settings-redux", framework: "solid", output, profile,
    });
    const script = await fs.readFile(output, "utf8");
    const messages = [];
    const requests = [];
    const host = vm.createContext({
      console, queueMicrotask, performance, setTimeout, clearTimeout,
      cavettoEmit(raw) {
        for (const op of JSON.parse(raw)) if (op[0] === "text") messages.push(op[2]);
      },
      __cavettoNetworkRequest(request) {
        requests.push(request);
        return { data: { ok: true } };
      },
    });
    vm.runInContext(script, host, { filename: output, timeout: 10_000 });
    host.__cavettoTick();
    for (const hook of hooks) {
      assert.equal(Object.hasOwn(host, hook), profile === "debug", profile + " global " + hook);
      if (profile === "release") assert(!script.includes(hook), "retained " + hook);
    }
    function click(publicId) {
      assert.equal(host.__cavettoDispatchEvent({ publicId, eventType: "click" }), true, publicId);
      host.__cavettoTick();
    }
    // saveWithRetry awaits the dependency bridge before publishing a terminal state.
    async function clickAndWait(publicId, message) {
      const first = messages.length;
      click(publicId);
      for (let turn = 0; turn < 8; turn++) {
        if (messages.slice(first).includes(message)) return;
        await new Promise(resolve => setImmediate(resolve));
        host.__cavettoTick();
      }
      assert.fail(profile + " did not emit " + message);
    }
    click("retries-inc-btn");
    await clickAndWait("save-btn", "save:fault");
    assert(messages.includes("save:fault"));
    assert.equal(requests.length, 0);
    await clickAndWait("retry-save-btn", "save:saved");
    assert.equal(requests.length, 1);
    assert.equal(requests[0].body.retries, 2);
    assert(messages.includes("save:saved"));

    if (profile === "debug") {
      const provider = "settings.redux.runtime";
      const read = () => JSON.parse(host.__cavettoReadProviders(provider)).values;
      host.__cavettoEditProvider(provider, "retries", 4);
      assert.equal(read().retries, 4);
      host.__cavettoDispatchStoreAction("settingsStore", { type: "settings/setRetries", payload: 5 });
      assert.equal(read().retries, 5);
      assert.equal(host.__cavettoHmrApply("apps/settings-redux/App.tsx", "rev-test").ok, true);
      assert.equal(read().hmrVersion, 2);
      assert.equal(read().retries, 5);
      assert.equal(JSON.parse(host.__cavettoSetDependencyBridge({ enabled: true })).enabled, true);
      host.__cavettoInstallHostOverride({ override_id: "fault", port_id: "settings.storage", fault: true });
      click("save-btn");
      const calls = JSON.parse(host.__cavettoTakeDependencyCalls());
      assert.equal(calls.length, 1);
      assert.equal(calls[0].port, "settings.storage");
      assert.equal(read().saveState, "saving");
      assert.equal(JSON.parse(host.__cavettoResolveDependencyCall({
        id: calls[0].id, error: "fixture storage failure",
      })).resolved, true);
      await new Promise(resolve => setImmediate(resolve));
      host.__cavettoTick();
      assert.equal(read().saveState, "fault");
      assert.equal(requests.length, 1);
      assert.equal(JSON.parse(host.__cavettoRemoveHostOverride("fault")).removed, true);
      assert.equal(host.__cavettoHostOverrides.size, 0);
    }
  }
});
