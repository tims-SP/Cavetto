// Drive the static entry, application and real SpiderMonkey command queue.
// Stand in for generated bindings, browser I/O and the Foundation providers.
import assert from "node:assert/strict";
import {getEventListeners} from "node:events";
import {readFile} from "node:fs/promises";
import test from "node:test";
import {setImmediate} from "node:timers/promises";
import vm from "node:vm";

const web = new URL("../../platforms/web/", import.meta.url);
const source = path => readFile(new URL(path, web), "utf8");
const start = await source("site/start.js");
const application = await source("site/application.js");
const engine = await source("cavetto-spidermonkey.js");

class Element extends EventTarget {
  hidden = true;
  hasAttribute() { return this.hidden; }
  setAttribute() { this.hidden = true; }
  removeAttribute() { this.hidden = false; }
}

async function open(block) {
  const window = new EventTarget();
  const calls = [];
  const timers = new Set();
  const elements = new Map();
  const get = key => {
    if (!elements.has(key)) elements.set(key, new Element());
    return elements.get(key);
  };
  get("#startup").hidden = false;
  const delay = Promise.withResolvers();
  const step = name => {
    calls.push(name);
    if (name === block) return delay.promise;
  };
  const context = vm.createContext({
    window, self:window, top:window, HTMLElement:Element, document:{querySelector:get},
    isSecureContext:true, crossOriginIsolated:true, innerWidth:800, innerHeight:600,
    AbortSignal, AbortController, performance, queueMicrotask, URL, location:web,
    setTimeout(fn) { timers.add(fn); return fn; }, clearTimeout(fn) { timers.delete(fn); },
    navigator:{platform:"Linux", storage:{getDirectory() {}}, locks:{
      async request(_, options, run) {
        assert.equal(options.ifAvailable, true);
        try { await run({}); } finally { calls.push("release"); }
      },
    }},
    WebAssembly:{Module:WebAssembly.Module, compileStreaming:async response => {
      const {path} = await response;
      if (path.includes("rune")) await step("compile");
    }},
    fetch:async path => ({path, ok:true, text:() => "", json:() => ({
      manifest:JSON.stringify({artifact_id:"shell:release"}), source:"",
    })}),
    Worker:class {
      postMessage() { this.onmessage({data:[]}); }
      terminate() {}
    },
  });
  const turn = {revision:4, instances:8, batches:[[]]};
  const modules = new Map();
  function stub(name, exports) {
    modules.set("./" + name + ".js", new vm.SyntheticModule(Object.keys(exports), function() {
      for (const [key, value] of Object.entries(exports)) this.setExport(key, value);
    }, {context}));
  }
  stub("apps/releases", {default:{"shell.js":"integrity"}});
  stub("pkg/cavetto_rune_web_host", {
    default:() => step("init"), CavettoCaptions:null, parse_local_feed() {},
    cavetto_web_validate_batches:() => step("validate"), cavetto_web_snapshot:() => "{}",
    cavetto_web_commit_batch:() => step("commit"),
    cavetto_web_start() {
      step("start");
      if (block === "error") throw Error("invalid viewport");
    },
  });
  stub("files-webdav", {filesWebDAV:null});
  stub("package-review", {packageReview:null});
  stub("cavetto-image-sharing", {createImageShareAdapter:null});
  stub("cavetto-local-file", {fileGesture() {}, trackFileGestures() {}});
  stub("cavetto-foundation", {async foundation() {
    await step("prepare");
    return {
      initial:turn, close:() => step("close"), mediaFrame:() => step("frame"),
      async dispatch() { await step("action"); return turn; },
    };
  }});
  const load = name => {
    const module = modules.get(name);
    assert.ok(module, name);
    return module;
  };
  const options = {context, initializeImportMeta(meta) { meta.url = web.href; },
    importModuleDynamically:async name => load(name)};
  modules.set("./cavetto-spidermonkey.js", new vm.SourceTextModule(engine, options));
  modules.set("./application.js", new vm.SourceTextModule(application, options));
  for (const module of modules.values()) {
    if (module.status === "unlinked") await module.link(load);
    await module.evaluate();
  }
  const entry = new vm.SourceTextModule(start, options);
  await entry.link(load);
  await entry.evaluate();
  await setImmediate();
  return {get, calls, timers, window, resume:delay.resolve,
    count:name => calls.filter(value => value === name).length,
    fire:name => window.dispatchEvent(new Event(name)),
    frame:(revision = 4) => window.__cavettoWebHostOnFrame(1n, revision, true),
    click:() => window.__cavettoWebHostOnEvents("[]", {
      resolve() { step("resolve"); return '[{"scene_revision":4}]'; },
      free() { step("free"); },
    }),
  };
}

for (const phase of ["compile", "init", "prepare"]) {
  test(`pagehide while waiting for ${phase} never publishes the incoming workspace`, async () => {
    const page = await open(phase);
    assert.equal(page.count(phase), 1);
    page.fire("pagehide");
    await setImmediate();
    assert.equal(page.count("release"), 0);
    page.resume();
    await setImmediate();
    assert.equal(page.count("init"), phase === "compile" ? 0 : 1);
    assert.equal(page.count("start"), phase === "prepare" ? 1 : 0);
    assert.equal(page.count("close"), phase === "prepare" ? 1 : 0);
    if (phase === "prepare") assert.deepEqual(page.calls.slice(-2), ["close", "release"]);
    assert.equal(page.count("commit"), 0);
    assert.equal(page.count("release"), 1);
    assert.equal(page.timers.size, 0);
    assert.ok(page.get("#retry").hidden);
  });
}

for (const reason of ["pagehide", "runepanic"]) {
  test(`${reason} retires pending input, late batches and queued frames`, async () => {
    const page = await open("action");
    assert.equal(page.count("commit"), 1);
    page.frame(3);
    await setImmediate();
    assert.ok(!page.get("#startup").hidden);
    page.frame();
    await setImmediate();
    assert.ok(page.get("#startup").hidden);
    page.click();
    await setImmediate();
    assert.equal(page.count("action"), 1);
    page.click();
    page.frame();
    page.fire(reason);
    page.fire("runepanic");
    page.click();
    assert.equal(page.count("free"), 3);
    page.resume();
    await setImmediate();
    assert.equal(page.count("commit"), 1);
    assert.equal(page.count("frame"), 2);
    assert.equal(page.count("free"), 3);
    assert.equal(page.count("resolve"), 1);
    assert.equal(page.count("release"), reason === "pagehide" ? 1 : 0);
    assert.equal(page.get("#retry").hidden, reason === "pagehide");
    assert.equal(getEventListeners(page.window, "runepanic").length, 0);
  });
}

test("a synchronous host error leaves no frame timeout or panic listener", async () => {
  const page = await open("error");
  assert.equal(page.count("start"), 1);
  assert.equal(page.count("release"), 1);
  assert.ok(!page.get("#retry").hidden);
  assert.equal(page.timers.size, 0);
  assert.equal(getEventListeners(page.window, "runepanic").length, 0);
});

for (const reason of ["pagehide", "timeout"]) {
  test(`${reason} while waiting for the first visible frame releases the lock`, async () => {
    const page = await open();
    assert.equal(page.count("commit"), 1);
    assert.equal(page.count("release"), 0);
    if (reason === "pagehide") page.fire(reason);
    else for (const expire of page.timers) expire();
    page.frame();
    await setImmediate();
    assert.equal(page.count("frame"), 0);
    assert.equal(page.count("release"), 1);
    assert.equal(page.get("#retry").hidden, reason === "pagehide");
  });
}

test("a live input commits once and releases its handle before pagehide", async () => {
  const page = await open();
  page.frame();
  await setImmediate();
  page.click();
  await setImmediate();
  assert.equal(page.count("commit"), 2);
  assert.equal(page.count("free"), 1);
  page.fire("pagehide");
  await setImmediate();
  assert.equal(page.count("free"), 1);
  assert.equal(page.count("release"), 1);
});
