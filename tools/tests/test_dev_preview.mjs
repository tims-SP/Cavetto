import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import "./test_preview_preparation.mjs";
import { workerWasm } from "./web-worker-fixture.mjs";
import { previewChange, previewPlan } from "../dev-preview.mjs";
import { projectLock, retainReady } from "../project-dev.mjs";
import { instantiateWasi, runWasi, verifyVideoReactor } from "../../platforms/web/cavetto-wasi.js";
import { chooseLocalFile, fileGesture, projectPicker, readLocalFeed, trackFileGestures,
  validateFeedText } from "../../platforms/web/cavetto-local-file.js";

test("empty WASI iovecs do not wait for stdin or consume a turn", async t => {
  const memory = new WebAssembly.Memory({initial:1});
  const view = new DataView(memory.buffer);
  let read, requests = 0;
  t.mock.method(WebAssembly, "instantiate", async (_, imports) => {
    read = imports.wasi_snapshot_preview1.fd_read;
    return {exports:{memory}};
  });
  await instantiateWasi(null, () => { requests++; return Uint8Array.of(51, 52); });
  assert.equal(read(0, -1, 0, 32), 0);
  view.setUint32(32, 99, true);
  assert.equal(read(0, 0, 2, 32), 0);
  assert.equal(view.getUint32(32, true), 0);
  assert.equal(requests, 0);
  view.setUint32(8, 64, true);
  view.setUint32(12, 1, true);
  assert.equal(read(0, 0, 2, 32), 0);
  assert.equal(view.getUint32(32, true), 1);
  assert.equal(view.getUint8(64), 51);
  assert.equal(read(0, 0, 1, 32), 0);
  assert.equal(read(0, 8, 1, 32), 0);
  assert.equal(view.getUint8(64), 52);
  assert.equal(requests, 1);
});

test("WASI checks all vectors and the result pointer before consuming either stream", async t => {
  const memory = new WebAssembly.Memory({initial:1});
  const view = new DataView(memory.buffer);
  const end = view.byteLength;
  const output = [];
  let wasi, reads = 0;
  t.mock.method(WebAssembly, "instantiate", async (_, imports) => {
    wasi = imports.wasi_snapshot_preview1;
    return {exports:{memory}};
  });
  await instantiateWasi(null, () => { reads++; return Uint8Array.of(65, 66); },
    (_fd, text) => output.push(text));
  const block = (at, start) => {
    view.setUint32(at, start, true);
    view.setUint32(at + 4, 1, true);
  };
  block(0, 64);
  block(8, end);
  block(end - 8, 64);
  view.setUint8(64, 67);
  view.setUint32(32, 99, true);
  for (const [iov, count, size] of [[0, 2, 32], [end - 8, 2, 32], [0, 1, end - 3]]) {
    assert.throws(() => wasi.fd_read(0, iov, count, size), RangeError);
    assert.throws(() => wasi.fd_write(1, iov, count, size), RangeError);
    assert.equal(reads, 0);
    assert.deepEqual(output, []);
    assert.equal(view.getUint8(64), 67);
    assert.equal(view.getUint32(32, true), 99);
  }
  block(8, 65);
  assert.equal(wasi.fd_read(0, 0, 2, 32), 0);
  assert.equal(reads, 1);
  assert.equal(view.getUint32(32, true), 2);
  assert.equal(wasi.fd_write(1, 0, 2, 32), 0);
  assert.deepEqual(output, ["A", "B"]);
});

test("A valid but unrelated WebAssembly module is not a video reactor", () => {
  const empty = new WebAssembly.Module(Uint8Array.of(0,97,115,109,1,0,0,0));
  assert.throws(() => verifyVideoReactor(empty), /Unsupported Web video decoder ABI/);
});

test("WASI reactor initialization stays with the caller", async t => {
  const initialize = t.mock.fn();
  const instance = {exports:{_initialize:initialize}};
  const media = {read_at() {}};
  t.mock.method(WebAssembly, "instantiate", async (_, imports) => {
    assert.equal(imports.cavetto_media, media);
    return instance;
  });
  const reactor = await instantiateWasi(null, null, null, {cavetto_media:media});
  assert.equal(reactor, instance);
  assert.equal(initialize.mock.callCount(), 0);
  reactor.exports._initialize();
  assert.equal(initialize.mock.callCount(), 1);
});

test("a WASI command needs memory and an entry point even without stream I/O", async t => {
  const instantiate = t.mock.method(WebAssembly, "instantiate");
  for (const bytes of [workerWasm(0, 0), workerWasm(2)]) {
    const module = new WebAssembly.Module(bytes);
    await assert.rejects(runWasi(module, null, null), /WASI command with _start and memory/);
  }
  assert.equal(instantiate.mock.callCount(), 0);
});

test("WASI command completion finishes each UTF-8 stream without hiding a trap", async t => {
  const command = new WebAssembly.Module(workerWasm());
  const complete = new WebAssembly.Module(workerWasm());
  const trap = new WebAssembly.Module(workerWasm());
  const memory = new WebAssembly.Memory({initial:1});
  const view = new DataView(memory.buffer);
  const output = ["", "", ""];
  const write = (fd, text) => { output[fd] += text; };
  t.mock.method(WebAssembly, "instantiate", async (module, {wasi_snapshot_preview1:wasi}) => ({
    exports:{memory, _start() {
      function send(fd, ...chunks) {
        let cursor = 64;
        for (const [index, bytes] of chunks.entries()) {
          view.setUint32(8*index, cursor, true);
          view.setUint32(8*index+4, bytes.length, true);
          new Uint8Array(memory.buffer, cursor, bytes.length).set(bytes);
          cursor += bytes.length;
        }
        assert.equal(wasi.fd_write(fd, 0, chunks.length, 32), 0);
        assert.equal(view.getUint32(32, true), cursor - 64);
      }
      send(1, [34, 0xe9]);
      send(2, [0xe6], [0xb0, 0xb4, 0xe6]);
      send(1, [0x9b], [0xaa, 34]);
      if (module !== complete) send(1, [0xe9, 0x9b]);
      if (module === trap) wasi.proc_exit(1);
    }},
  }));
  await runWasi(complete, null, write);
  assert.deepEqual(output, ["", '"雪"', "水\ufffd"]);
  output.fill("");
  await assert.rejects(runWasi(command, null, write), /Incomplete WASI stdout/);
  assert.equal(output[1], '"雪"\ufffd');
  assert.equal(output[2], "水\ufffd");
  assert.throws(() => JSON.parse(output[1]), SyntaxError);
  output.fill("");
  await assert.rejects(runWasi(trap, null, write), /WASI exit 1/);
  assert.deepEqual(output, ["", '"雪"', "水"]);
});

test("A local feed needs a gesture and a single bounded UTF-8 document", async () => {
  assert.deepEqual(await chooseLocalFile().result, {code:"DENIED"});
  for (const text of ["", "  ", "\x00", "\x0b", "\ufffe", "\uffff", " -----BEGIN OPENSSH PRIVATE KEY-----"]) {
    assert.equal(validateFeedText(text), "INVALID_FILE");
  }
  assert.deepEqual(await readLocalFeed(new File(["<rss/>"], "private.key")),
                   {ok:false, code:"INVALID_FILE"});
  assert.deepEqual(await readLocalFeed(new File([Uint8Array.of(0xc0)], "x.rss")),
                   {ok:false, code:"INVALID_ENCODING"});
  assert.deepEqual(await readLocalFeed(new File(["\ufeff\ufeff<feed/>"], "x.rss")),
                   {ok:false, code:"INVALID_CONTENT"});
  assert.deepEqual(await readLocalFeed(new File(["\ufeff<feed>阅读</feed>"], "本地.ATOM")),
                   {ok:true, text:"<feed>阅读</feed>"});
  assert.equal(validateFeedText("x".repeat(2 << 20)), undefined);
  assert.deepEqual(await readLocalFeed({
    name:"large.xml", size:(2 << 20) + 1, arrayBuffer() { assert.fail("large file was read"); },
  }), {ok:false, code:"TOO_LARGE"});
});

test("File choice opens once when showPicker silently consumes the gesture", async t => {
  const original = Object.getOwnPropertyDescriptor(globalThis, "document");
  const opened = [];
  const inputs = [];
  let removed = 0;
  class FileInput extends EventTarget {
    showPicker() { this.consumed = true; }
    click() { if (!this.consumed) opened.push(this); }
    remove() { removed++; }
  }
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "document", original);
    else delete globalThis.document;
  });
  globalThis.document = {
    createElement: () => new FileInput(),
    body: {appendChild(input) { inputs.push(input); }},
  };
  assert.deepEqual(await chooseLocalFile(() => false).result, {code:"DENIED"});
  assert.equal(inputs.length, 0);
  const first = chooseLocalFile(() => true);
  t.after(first.cancel);
  assert.equal(opened.length, 1);
  assert.equal(opened[0], inputs[0]);
  assert.equal(opened[0].accept, ".xml,.rss,.atom");
  assert.deepEqual(await chooseLocalFile(() => true).result, {code:"BUSY"});
  assert.equal(inputs.length, 1);
  const file = new File(["<rss/>"], "test.xml");
  opened[0].files = [file];
  opened[0].dispatchEvent(new Event("change"));
  assert.equal((await first.result).file, file);
  const next = chooseLocalFile(() => true, ["opml"]);
  t.after(next.cancel);
  assert.equal(opened.length, 2);
  assert.equal(opened[1].accept, ".opml");
  opened[0].dispatchEvent(new Event("cancel"));
  assert.equal(removed, 1);
  opened[1].dispatchEvent(new Event("cancel"));
  assert.deepEqual(await next.result, {code:"CANCELLED"});
  assert.equal(removed, 2);
  FileInput.prototype.click = () => { throw new DOMException("Blocked", "NotAllowedError"); };
  assert.deepEqual(await chooseLocalFile(() => true).result, {code:"DENIED"});
  assert.equal(removed, 3);
});

function pickerPage(t) {
  class Element extends EventTarget {
    closest() { return this; }
    showModal() { this.open = true; }
    close() { this.open = false; }
    click() {}
    remove() {}
    fire(type, fields) {
      const event = new Event(type);
      Object.defineProperty(event, "isTrusted", {value:true});
      Object.defineProperty(event, "eventPhase", {value:Event.AT_TARGET});
      this.dispatchEvent(Object.assign(event, {button:0, isPrimary:true}, fields));
    }
  }
  const window = new Element();
  const nodes = new Map();
  const document = Object.assign(new Element(), {
    visibilityState:"visible", createElement:() => new Element(), body:{appendChild() {}},
    getElementById(id) {
      if (!nodes.has(id)) nodes.set(id, new Element());
      return nodes.get(id);
    },
  });
  const browser = {window, self:window, top:window, document, navigator:{userActivation:{isActive:true}}};
  for (const [key, value] of Object.entries(browser)) {
    const original = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, {configurable:true, value});
    t.after(() => {
      if (original) Object.defineProperty(globalThis, key, original);
      else delete globalThis[key];
    });
  }
  return {window, document};
}

for (const reason of ["deadline", "pagehide"]) {
  test("a native file choice cannot finish after " + reason, async t => {
    const {window, document} = pickerPage(t);
    document.defaultView = window;
    let now = 50, removed = 0, input;
    t.mock.method(performance, "now", () => now);
    document.body.appendChild = node => {
      input = node;
      node.remove = () => { removed++; };
    };
    const file = new File(["<rss/>"], "reader.xml");
    const old = chooseLocalFile(() => true);
    t.after(old.cancel);
    const stale = input;
    stale.files = [file];
    // The browser can deliver change before a delayed timer gets its turn.
    if (reason === "deadline") now += 120000;
    else window.fire("pagehide");
    stale.fire("change");
    assert.deepEqual(await old.result, {code:reason === "deadline" ? "TIMEOUT" : "CANCELLED"});
    assert.equal(removed, 1);
    const retry = chooseLocalFile(() => true);
    t.after(retry.cancel);
    stale.fire("cancel");
    input.files = [file];
    input.fire("change");
    assert.equal((await retry.result).file, file);
    assert.equal(removed, 2);
  });
}

test("a denied file gesture cannot be reused after returning to the tab", t => {
  const {window, document} = pickerPage(t);
  trackFileGestures();
  let grant;
  window.addEventListener("click", () => {
    grant = fileGesture([{event_type:"click", phase:"target"}]);
  });
  window.fire("pointerdown");
  window.fire("click");
  document.visibilityState = "hidden";
  assert.equal(grant(), false);
  document.visibilityState = "visible";
  assert.equal(grant(), false);
  window.fire("pointerdown");
  window.fire("click");
  assert.equal(grant(), true);
  assert.equal(grant(), false);
});

test("queued file gestures expire across page handoff, hidden tabs and pointer cancellation", t => {
  const {window, document} = pickerPage(t);
  trackFileGestures();
  const claim = () => fileGesture([{event_type:"click", phase:"target"}]);
  let grant;
  window.addEventListener("click", () => { grant = claim(); });
  for (const type of ["visibilitychange", "pagehide", "pointercancel"]) {
    window.fire("pointerdown");
    window.fire("click");
    const queued = grant;
    if (type === "visibilitychange") {
      document.visibilityState = "hidden";
      document.fire(type);
      document.visibilityState = "visible";
      document.fire(type);
    } else window.fire(type);
    assert.equal(queued(), false, type);
    window.fire("click");
    assert.equal(grant, undefined, type);
  }
  for (const key of ["Enter", " "]) {
    window.fire("keydown", {key});
    window.fire("click");
    assert.equal(grant(), true);
  }
});

test("a cancelled chooser cannot close the next generation's recipient dialog", async t => {
  const {document} = pickerPage(t);
  const dialog = document.getElementById("cavetto-picker-dialog");
  const start = app => {
    const controller = new AbortController();
    t.after(() => controller.abort());
    const picker = projectPicker(app, async () => ({ok:true}), () => {}, controller.signal);
    picker.accept(JSON.stringify({picker:{kind:"feed", requestId:1}}));
    return controller;
  };
  const old = start("org.example.old");
  await new Promise(resolve => setImmediate(resolve));
  assert.ok(dialog.open);
  document.getElementById("cavetto-picker-open").fire("click");
  assert.equal(dialog.open, false);
  start("org.example.new");
  old.abort();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(document.getElementById("cavetto-picker-app").textContent, "org.example.new");
  assert.ok(dialog.open);
});

for (const phase of ["prompt", "read", "queued reply"]) {
  test("pagehide retires a project file selection during " + phase, async t => {
    const {window, document} = pickerPage(t);
    const controller = new AbortController();
    t.after(() => controller.abort());
    const calls = [];
    const picker = projectPicker("org.example.notes", async ({action}) => {
      calls.push(action);
      return {ok:true};
    }, () => calls.push("wake"), controller.signal);
    const dialog = document.getElementById("cavetto-picker-dialog");
    const read = Promise.withResolvers();
    const bytes = new TextEncoder().encode("<rss/>");
    picker.accept(JSON.stringify({picker:{kind:"feed", requestId:1}}));
    await new Promise(resolve => setImmediate(resolve));
    assert.ok(dialog.open);
    if (phase !== "prompt") {
      let input;
      document.body.appendChild = node => { input = node; };
      document.getElementById("cavetto-picker-open").fire("click");
      input.files = [{name:"local.xml", size:bytes.length, arrayBuffer:() => read.promise}];
      input.fire("change");
      if (phase === "queued reply") read.resolve(bytes.buffer);
      await new Promise(resolve => setImmediate(resolve));
    }
    window.fire("pagehide");
    read.resolve(bytes.buffer);
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(dialog.open, false);
    assert.equal(picker.next(), undefined);
    assert.deepEqual(calls, phase === "queued reply" ? ["begin","finish","wake"] : ["begin"]);
  });
}

test("Project choices cannot be replayed or delivered into a later generation", async t => {
  pickerPage(t);
  const controller = new AbortController();
  const calls = [];
  let wakes = 0;
  const picker = projectPicker("org.example.notes", async request => {
    calls.push(request);
    return {ok:false, code:"DENIED"};
  }, () => wakes++, controller.signal);
  const accept = requestId => picker.accept(JSON.stringify({picker:{kind:"feed", requestId}}));
  picker.accept("");
  for (const id of [0, null, 1.1, "1", 4294967296]) assert.throws(() => accept(id));
  assert.throws(() => picker.accept('{"picker":{"requestId":1,"kind":"url"}}'));
  accept(1);
  assert.throws(() => accept(1));
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(calls, [{action:"begin", requestId:1, kind:"feed", text:undefined}]);
  assert.equal(wakes, 1);
  assert.deepEqual(picker.next(), {type:"file.picker", requestId:1, result:{ok:false, code:"DENIED"}});
  accept(2);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(wakes, 2);
  accept(3);
  controller.abort();
  accept(4);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(picker.next(), undefined);
  assert.equal(wakes, 2);
  assert.deepEqual(calls.map(call => call.requestId), [1, 2, 3]);
});

test("Web Preview respects Cargo paths and separates RPC, browser and native sessions", t => {
  const previous = process.env.CARGO_TARGET_DIR;
  t.after(() => {
    if (previous === undefined) delete process.env.CARGO_TARGET_DIR;
    else process.env.CARGO_TARGET_DIR = previous;
  });
  process.env.CARGO_TARGET_DIR = "独立 构建";
  const plan = previewPlan(["--spidermonkey"]);
  assert.equal(plan.ready, path.resolve(".cavetto/web-runtime-ready.json"));
  assert.equal(plan.binDir, path.resolve("独立 构建/debug"));
  assert.equal(plan.wasm, path.resolve("独立 构建/wasm32-unknown-unknown/release/cavetto_rune_web_host.wasm"));
  for (const arg of ["dist/shell.debug.js", "127.0.0.1:0", "127.0.0.1:8788"]) {
    assert.ok(plan.bridgeArgs.includes(arg));
  }
  assert.equal(plan.bridgeArgs.includes("--feed"), false, "Ordinary preview must not override a saved feed");
  const explicit = previewPlan(["--feed=阅读 记录.xml"]);
  assert.equal(explicit.bridgeArgs[explicit.bridgeArgs.indexOf("--feed") + 1], path.resolve("阅读 记录.xml"));
  assert.throws(() => previewPlan(["--feed="]));
  const settings = previewPlan(["--target=settings-redux", "--port", "9050", "--tls", "--no-watch"]);
  assert.ok(settings.bridgeArgs.includes("redux"));
  assert.ok(settings.bridgeArgs.includes("127.0.0.1:9050"));
  assert.ok(settings.bridgeArgs.includes("--tls"));
  assert.equal(settings.bridgeArgs.includes("--feed"), false);
  assert.equal(settings.noWatch, true);
});

test("only repeated changes to one source module allow a selective preview rebuild", () => {
  const directory = "packages/ui-kit";
  const file = path.join("src", "button.tsx");
  const moduleId = "packages/ui-kit/src/button.tsx";
  assert.equal(previewChange(null, "change", directory, file), moduleId);
  assert.equal(previewChange(moduleId, "change", directory, file), moduleId);
  assert.equal(previewChange(moduleId, "change", directory, "src/panel.tsx"), "");
  assert.equal(previewChange(null, "rename", directory, file), "");
  assert.equal(previewChange(null, "change", directory, null), "");
  assert.equal(previewChange("", "change", directory, file), "");
  assert.equal(previewChange(null, "change", "apps", "package.json"), "");
});

test("an installed shell never watches or substitutes development sources", () => {
  const plan = previewPlan(["--installation", "signed package", "--publisher-key=publisher.pub"]);
  assert.equal(plan.noWatch, true);
  assert.ok(plan.bridgeArgs.includes("dist/shell.js"));
  assert.ok(plan.bridgeArgs.includes("signed package"));
  for (const args of [["--installation=x"], ["--publisher-key=y"], ["--port=65536"], ["--port="],
    ["--target=../custom"], ["--target=solid", "--feed=feed.xml"], ["--hermes"], ["--unknown"]]) {
    assert.throws(() => previewPlan(args));
  }
});

test("external projects own their config, source and storage namespace", t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "Cavetto 项目 "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  assert.throws(() => previewPlan(["--project", dir]), /cavetto.json/);
  writeFileSync(path.join(dir, "cavetto.json"), "{}");
  assert.equal(previewPlan(["--project=" + dir, "--no-watch"]).project, realpathSync(dir));
  assert.throws(() => previewPlan(["--project", dir, "--project", dir]), /Duplicate/);
  for (const option of ["--feed=x", "--target=solid", "--port=0", "--installation=x"]) {
    assert.throws(() => previewPlan(["--project", dir, option]), /--project/);
  }
});

test("Web Preview resolves project aliases to the same canonical root", t => {
  const root = mkdtempSync(path.join(os.tmpdir(), "Cavetto Web "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dir = mkdtempSync(path.join(root, "项目 "));
  writeFileSync(path.join(dir, "cavetto.json"), "{}");
  const alias = path.join(root, "alias");
  symlinkSync(dir, alias, "junction");
  assert.equal(previewPlan(["--project", alias]).project, realpathSync(dir));
});

test("cleanup is scoped to a verified session and process and preserves native ready data", t => {
  const root = mkdtempSync(path.join(os.tmpdir(), "Cavetto Web "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const native = path.join(root, "runtime-ready.json");
  const web = path.join(root, "web-runtime-ready.json");
  const record = { schema: "cavetto-runtime-ready/v1", pid: process.pid, session_id: "web" };
  writeFileSync(native, "native session");
  writeFileSync(web, JSON.stringify(record));
  assert.throws(() => retainReady(web, "", process.pid));
  assert.throws(() => retainReady(web, "obsolete", process.pid));
  assert.throws(() => retainReady(web, "web", process.pid + 1));
  assert.deepEqual(JSON.parse(readFileSync(web, "utf8")), record);
  retainReady(web, "web", process.pid)();
  assert.equal(existsSync(web), false);
  assert.equal(readFileSync(native, "utf8"), "native session");
});

test("preview cleanup preserves a byte-identical replacement and an edited original", t => {
  const root = mkdtempSync(path.join(os.tmpdir(), "Cavetto Web "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const file = path.join(root, "web-runtime-ready.json");
  const bytes = JSON.stringify({ schema: "cavetto-runtime-ready/v1", pid: process.pid, session_id: "web" });
  writeFileSync(file, bytes);
  const retire = retainReady(file, "web", process.pid);
  const next = path.join(root, "next");
  writeFileSync(next, bytes);
  renameSync(next, file);
  retire();
  assert.equal(readFileSync(file, "utf8"), bytes);
  const current = retainReady(file, "web", process.pid);
  writeFileSync(file, bytes + " ");
  current();
  assert.equal(readFileSync(file, "utf8"), bytes + " ");
});

test("a second repository launcher cannot replace an in-progress Web build", async t => {
  const root = mkdtempSync(path.join(os.tmpdir(), "Cavetto Web lock "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const unlock = await projectLock(root, "web-build", 0);
  const file = path.join(root, ".cavetto", "web-build.lock");
  const owner = readFileSync(file, "utf8");
  try {
    const module = new URL("../dev-preview.mjs", import.meta.url).href;
    const check = spawnSync(process.execPath, ["--input-type=module", "--eval", `
      import assert from "node:assert/strict";
      import { preparePreview, previewPlan } from ${JSON.stringify(module)};
      const plan = previewPlan(["--rebuild-wasm"]);
      assert.equal(plan.rebuildWasm, true);
      await assert.rejects(preparePreview(plan), /Project busy [(]web-build[)]/);
    `], { cwd: root, encoding: "utf8", timeout: 30000 });
    assert.equal(check.status, 0, check.stderr);
    assert.equal(readFileSync(file, "utf8"), owner);
    assert.equal(existsSync(path.join(root, "pkg")), false);
  } finally {
    unlock();
  }
  assert.equal(existsSync(file), false);
});

test("Web Node selection survives rebuilds and cannot override signed packages", () => {
  const flag = "--node-compat=feed-reader";
  assert.deepEqual(previewPlan([flag]).nodeFlags, [flag]);
  assert.ok(previewPlan([flag]).bridgeArgs.includes(flag));
  assert.ok(!previewPlan([]).bridgeArgs.includes(flag));
  assert.throws(() => previewPlan([flag, "--installation=x", "--publisher-key=z"]), /Node/);
  assert.throws(() => previewPlan([flag, flag]), /Node/);
  assert.throws(() => previewPlan(["--node-compat=feed-reader,"]), /Node/);
});
