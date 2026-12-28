import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { alive, launchProject, projectLock, readInfo, retainReady, verifyPreviewBinding } from "../project-dev.mjs";
import { checkWebBinding, checkWebImports, generatedImports } from "../web-abi.mjs";

test("Runtime imports must bind exactly the functions exposed by the paired Rune host", () => {
  const host = ["cavetto_web_start_0123456789abcdef", "cavetto_web_snapshot", "other_symbol"];
  const runtime = "import * as runeHost from '/pkg/cavetto_rune_web_host.js';\n" +
    "import init, {\n  cavetto_web_start as boot,\n  cavetto_web_snapshot,\n" +
    "} from '/pkg/cavetto_rune_web_host.js';\n";
  assert.equal(checkWebImports(host, runtime), 2);
  assert.equal(checkWebImports(host, runtime.replace(" as boot", "")), 2);
  assert.throws(() => checkWebImports(["unrelated"], runtime), /exports no cavetto_web_/);
  assert.throws(() => checkWebImports(host, runtime.replace("cavetto_web_start", "cavetto_web_old")),
    /exported by host, unused by runtime: cavetto_web_start\nimported by runtime, missing from host: cavetto_web_old/);
  for (const replacement of ["", "// cavetto_web_snapshot", "/* cavetto_web_snapshot */",
    "another_fn as cavetto_web_snapshot,"]) {
    const changed = runtime.replace("cavetto_web_snapshot,", replacement) + "cavetto_web_snapshot();";
    assert.throws(() => checkWebImports(host, changed), /unused by runtime: cavetto_web_snapshot/);
  }
  const fake = "const fake = `\n" + runtime + "`;";
  for (const stale of [
    fake,
    runtime.replace("import init, ", "import "),
    runtime.replace("snapshot", "snapshot_0123456789abcdef"),
    runtime.replaceAll("/pkg/", "./"),
    runtime.replace("/pkg/", "./"),
    runtime.replace("import init, {", "import init, { CavettoOldCaptions,"),
  ]) {
    assert.throws(() => checkWebImports(host, stale), /ABI drift/);
  }
  assert.throws(() => checkWebImports(host, runtime.replaceAll("cavetto_rune_web_host", "unrelated")),
    /ABI drift/);
});

test("Static previews require the matching generated JS and caption class", () => {
  const functions = ["cavetto_web_start_0123456789abcdef", "unrelated"];
  const init = "async function initialize() {}\nexport { initialize as default };\n";
  const binding = init + "export function cavetto_web_start() {}\nexport class CavettoCaptions {\n" +
    "  constructor(input) {}\n  text_at(position) {}\n  free() {}\n}\n";
  checkWebBinding(functions, "throw Error('must never run');\n" + binding);
  checkWebBinding(functions, binding.replace(init, "export default async function() {}\n"));
  for (const stale of [
    binding.replace(init, "/* " + init + " */\n"),
    binding.replace(init, "export default 1;\n"),
    binding.replace(init, "export { default } from './stale.js';\n"),
    binding.replace("async function initialize", "async function* initialize"),
  ]) assert.throws(() => checkWebBinding(functions, stale), /Missing Web JS binding default initializer/);
  for (const stale of [
    binding.replace("export function", "export async function"),
    binding.replace("text_at(position)", "async text_at(position)"),
    "const fake = `\n" + binding + "`;",
    binding.replace("text_at(position)", "static text_at(position)"),
    binding.replace("text_at(position)", "get text_at()"),
    binding.replace("export function", "export default function"),
    binding.replace("export class", "class") + "\nexport class Other { text_at() {} }",
  ]) assert.throws(() => checkWebBinding(functions, stale), /Missing Web JS binding/);
  for (const name of ["export class", "export function", "constructor", "text_at", "free"]) {
    const stale = "/* " + binding + " */\n" + binding.replace(name, "missing");
    assert.throws(() => checkWebBinding(functions, stale), /Missing Web JS binding/);
  }
});

function project(t) {
  const root = mkdtempSync(path.join(os.tmpdir(), "Cavetto 调试 "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return root;
}

test("only a launcher holding its own project lock can release it", async t => {
  const root = project(t);
  const native = await projectLock(root, "native", 0);
  const web = await projectLock(root, "web", 0);
  const owner = path.join(root, ".cavetto/native.lock");
  await assert.rejects(projectLock(root, "native", 0), /Project busy/);
  web();
  assert(existsSync(owner));
  native();
  const other = await projectLock(root, "native", 0);
  const replacement = readFileSync(owner, "utf8");
  native();
  assert.equal(readFileSync(owner, "utf8"), replacement);
  other();
  assert(!existsSync(owner));
});

test("the next builder can recover a dead process's lock but cannot erase a malformed record", async t => {
  const root = project(t);
  const release = await projectLock(root, "build-debug", 0);
  const file = path.join(root, ".cavetto/build-debug.lock");
  release();
  const child = spawnSync(process.execPath, ["-e", ""], { timeout: 20_000 });
  assert.equal(child.status, 0);
  assert(!alive(child.pid));
  writeFileSync(file, JSON.stringify({ pid: child.pid, token: randomUUID() }));
  const next = await projectLock(root, "build-debug", 0);
  assert.equal(JSON.parse(readFileSync(file, "utf8")).pid, process.pid);
  next();
  writeFileSync(file, '{"pid":0}');
  await assert.rejects(projectLock(root, "build-debug", 0), /Invalid project lock/);
  assert.equal(readFileSync(file, "utf8"), '{"pid":0}');
});

test("project exit preserves a recreated ready file from the same session", t => {
  const file = path.join(project(t), "native-runtime-ready.json");
  const bytes = JSON.stringify({ schema: "cavetto-runtime-ready/v1", pid: process.pid, session_id: "app" });
  writeFileSync(file, bytes);
  const retire = retainReady(file, "app", process.pid);
  renameSync(file, file + ".old");
  writeFileSync(file, bytes);
  retire();
  assert.equal(readFileSync(file, "utf8"), bytes);
});

test("ready descriptors require a process and session, malformed contents stay private", t => {
  const file = path.join(project(t), "ready.json");
  const valid = { schema: "cavetto-runtime-ready/v1", pid: process.pid, session_id: "s" };
  assert.equal(readInfo(file), null);
  writeFileSync(file, JSON.stringify(valid));
  assert.deepEqual(readInfo(file), valid);
  for (const changes of [{ schema: "" }, { pid: 0 }, { pid: -1 }, { session_id: "" }]) {
    writeFileSync(file, JSON.stringify({ ...valid, ...changes }));
    assert.throws(() => readInfo(file), /Invalid ready descriptor/);
  }
  writeFileSync(file, "sensitive text " + randomUUID());
  assert.throws(() => readInfo(file), error => error.message === "Invalid ready descriptor " + file);
});

test("Web preflight requires Foundation dependencies, the chooser and media adapters before startup", async t => {
  const { root } = assets(t);
  const web = path.join(root, "platforms", "web");
  mkdirSync(web, { recursive: true });
  for (const name of ["cavetto-dev", "cavetto-web-bridge"]) {
    writeFileSync(path.join(root, name + (process.platform === "win32" ? ".exe" : "")), "", { mode: 0o700 });
  }
  for (const name of ["foundation", "spidermonkey-worker", "spidermonkey", "wasi", "web-runtime"]) {
    writeFileSync(path.join(web, "cavetto-" + name + ".js"), "export {}");
  }
  writeFileSync(path.join(web, "cavetto-web-runtime.html"), "<!doctype html>");
  for (const name of ["board-item-intake", "builtin-access", "local-file", "video", "video-static", "video-worker"]) {
    const file = "cavetto-" + name + ".js";
    await assert.rejects(launchProject({ project: root, binDir: root, web: true, webRoot: root }),
      error => error.code === "ENOENT" && path.basename(error.path) === file);
    writeFileSync(path.join(web, file), "");
    await assert.rejects(launchProject({ project: root, binDir: root, web: true, webRoot: root }),
      /empty Web asset/);
    writeFileSync(path.join(web, file), "export {}");
  }
  await assert.rejects(launchProject({ project: root, binDir: root, web: true, webRoot: root }),
    error => error.code === "ENOENT" && path.basename(error.path) === "cavetto_video.wasm");
  assert(!existsSync(path.join(root, ".cavetto")));
});

// One void function and one memory at index zero in their respective sections.
function workerWasm(startKind = 0, memoryKind = 2) {
  return Buffer.from([
    0, 97, 115, 109, 1, 0, 0, 0,
    1, 4, 1, 96, 0, 0, 3, 2, 1, 0, 5, 3, 1, 0, 1,
    7, 19, 2, 6, ...Buffer.from("memory"), memoryKind, 0, 6, ...Buffer.from("_start"), startKind, 0,
    10, 4, 1, 2, 0, 11,
  ]);
}

function assets(t) {
  const root = project(t);
  const pkg = path.join(root, "pkg");
  const write = (name, value) => writeFileSync(path.join(pkg, name), value);
  mkdirSync(path.join(pkg, "snippets", "rune-1"), { recursive: true });
  for (const name of ["Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf", "Inter-LICENSE.txt"]) {
    write(name, "fixture");
  }
  write("cavetto_rune_web_host_bg.wasm", Buffer.from([0, 97, 115, 109, 1, 0, 0, 0]));
  write("cavetto_spidermonkey.wasm", workerWasm());
  write("cavetto_rune_web_host.js", 'import { paint } from "./snippets/rune-1/inline.js";');
  write("snippets/rune-1/inline.js", 'import("./nested.js");');
  write("snippets/rune-1/nested.js", 'import "./inline.js"; throw Error("must not execute");');
  write("snippets/stale.js", 'import "./missing.js";');
  return { root, pkg, write };
}

test("only syntax referring to generated modules contributes to the import graph", () => {
  const script = [
    "// import './fake.js';",
    "/*\nexport * from './ignored.js';\n*/",
    "const example = \"import('./quoted.js')\";",
    "const template = `\nimport './text.js';\n`;",
    "import /* comment */ './side.js';",
    "export { value } from './other.js';",
    "export * from './all.js';",
    "void import('./dynamic.js');",
    "throw Error('not executed');",
  ].join("\n");
  assert.deepEqual(generatedImports(script), ["./side.js", "./other.js", "./all.js", "./dynamic.js"]);
});

test("Web preflight follows only reachable imports, tolerates cycles and rejects stale assets", t => {
  const { root, pkg, write } = assets(t);
  verifyPreviewBinding(root);
  rmSync(path.join(pkg, "snippets/rune-1/nested.js"));
  assert.throws(() => verifyPreviewBinding(root), /nested\.js/);
  write("snippets/rune-1/nested.js", "");
  assert.throws(() => verifyPreviewBinding(root), /empty Web asset/);
  write("snippets/rune-1/nested.js", "export {}");
  write("cavetto_rune_web_host_bg.wasm", "not a module");
  assert.throws(() => verifyPreviewBinding(root), /Invalid WASM header/);
});

test("Web preflight requires a SpiderMonkey command with function and memory exports", t => {
  const { root, write } = assets(t);
  verifyPreviewBinding(root);
  for (const invalid of [workerWasm().subarray(0, 8), workerWasm().subarray(0, -1), workerWasm(2), workerWasm(0, 0)]) {
    write("cavetto_spidermonkey.wasm", invalid);
    assert.throws(() => verifyPreviewBinding(root), /SpiderMonkey Worker/);
  }
});

test("The static media kit must include both redistribution notices and the reactor", t => {
  const { root, write } = assets(t);
  write("cavetto_video.RELINK.txt", "relink instructions");
  assert.throws(() => verifyPreviewBinding(root), /cavetto_video\.wasm/);
  write("cavetto_video.wasm", Buffer.from([0, 97, 115, 109, 1, 0, 0, 0]));
  assert.throws(() => verifyPreviewBinding(root), /cavetto_video\.LICENSE/);
  write("cavetto_video.LICENSE.txt", "  ");
  assert.throws(() => verifyPreviewBinding(root), /Empty redistribution notice/);
  write("cavetto_video.LICENSE.txt", "license");
  write("cavetto_video.RELINK.txt", "\n");
  assert.throws(() => verifyPreviewBinding(root), /Empty redistribution notice/);
  write("cavetto_video.RELINK.txt", "relink instructions");
  assert.throws(() => verifyPreviewBinding(root), /Unsupported Web video decoder ABI/);
});

test("Web preflight rejects relative imports outside the generated subtree", t => {
  const { root, write } = assets(t);
  for (const spec of ["../secret.js", "./snippets/../file.js", "./file.js",
    "./snippets/x.css", "./snippets/%2e%2e/file.js", "./snippets/\\file.js"]) {
    write("cavetto_rune_web_host.js", 'import "' + spec + '"');
    assert.throws(() => verifyPreviewBinding(root), /Unexpected relative import/);
  }
});

test("Web preflight requires packaged fonts and refuses linked snippets", t => {
  const { root, pkg, write } = assets(t);
  write("Inter-Regular.ttf", "");
  assert.throws(() => verifyPreviewBinding(root), /Inter-Regular\.ttf/);
  write("Inter-Regular.ttf", "fixture");
  const alias = path.join(pkg, "snippets", "linked");
  symlinkSync(path.join(pkg, "snippets", "rune-1"), alias, "junction");
  write("cavetto_rune_web_host.js", 'import "./snippets/linked/inline.js";');
  assert.throws(() => verifyPreviewBinding(root), /Symbolic link/);
});
