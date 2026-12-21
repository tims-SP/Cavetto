import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { buildApplication, workspaceRenderer } from "../app-build.mjs";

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
  const source = [
    'import { mount } from ' + JSON.stringify(path.resolve("packages/cavetto-sdk/src/index.ts")) + ';',
    'import { createElement as manual } from ' + JSON.stringify(path.resolve("renderers/solid.ts")) + ';',
    'function Nested() { return <label id="nested">Component</label>; }',
    'function Root() {',
    '  const props = { id: "spread" };',
    '  const count = 7;',
    '  const plain = manual("label", {id: "manual"});',
    '  return <column id="root">',
    '    <Nested />',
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
  assert.equal(dev.owner("single").node_ids.length, 1, "anonymous fragments must not gain an owner");
  assert.equal(dev.owner("manual"), undefined);
  assert.equal(execute(outputs.debug, false).owner("single"), undefined, "do not guess without a stack");
});
