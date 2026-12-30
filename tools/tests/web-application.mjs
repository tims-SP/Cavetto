// Drive the static entry, application and real SpiderMonkey command queue.
// Stand in for generated bindings, browser I/O and the Foundation providers.
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {setImmediate} from "node:timers/promises";
import vm from "node:vm";
import {workerWasm} from "./web-worker-fixture.mjs";

const web = new URL("../../platforms/web/", import.meta.url);
const source = path => readFile(new URL(path, web), "utf8");
const start = await source("site/start.js");
const application = await source("site/application.js");
const engine = await source("cavetto-spidermonkey.js");
const wasi = await source("cavetto-wasi.js");

class Element extends EventTarget {
  hidden = true;
  hasAttribute() { return this.hidden; }
  setAttribute() { this.hidden = true; }
  removeAttribute() { this.hidden = false; }
}

export async function open(block, clock = performance, hooks = {}) {
  const window = new EventTarget();
  const command = new WebAssembly.Module(workerWasm());
  const calls = [];
  const timers = new Set();
  const workers = new Map();
  const elements = new Map();
  const get = key => {
    if (!elements.has(key)) elements.set(key, new Element());
    return elements.get(key);
  };
  get("#startup").hidden = false;
  const delay = Promise.withResolvers();
  const download = new AbortController();
  const preparation = new AbortController();
  const closing = Promise.withResolvers();
  let readFeed, siteResources, vmWorker, lastDelay;
  let fault;
  const step = name => {
    calls.push(name);
    if (name === fault) throw Error("Host failure");
    if (name === block) return delay.promise;
  };
  const context = vm.createContext({
    window, self:window, top:window, HTMLElement:Element, document:{querySelector:get},
    isSecureContext:true, crossOriginIsolated:true, innerWidth:800, innerHeight:600,
    AbortSignal:{any:AbortSignal.any, timeout:ms => ms === 60000 ? download.signal :
      block === "engine" ? preparation.signal : AbortSignal.timeout(ms)},
    AbortController, performance:clock, queueMicrotask, URL, TextEncoder, Uint8Array, location:{reload:() => step("reload")},
    setTimeout(fn, ms) { lastDelay = ms; timers.add(fn); return fn; }, clearTimeout(fn) { timers.delete(fn); },
    navigator:{platform:"Linux", storage:{getDirectory() {}}, locks:{
      async request(_, options, run) {
        assert.equal(options.ifAvailable, true);
        try { await run({}); } finally { calls.push("release"); }
      },
    }},
    WebAssembly:{Module:WebAssembly.Module, compileStreaming:async response => {
      const {path} = await response;
      if (path.includes("rune")) {
        await step("compile");
        const parsers = ["preview_local_opml", "export_local_opml"];
        if (block === "parsers") parsers.push("parse_local_epub");
        return new WebAssembly.Module(workerWasm(0, 2, parsers));
      }
      assert.equal(path, "/pkg/cavetto_spidermonkey.wasm");
      await step("engine");
      if (calls.filter(name => name === "engine").length === 1) {
        if (block === "wrong-start") return new WebAssembly.Module(workerWasm(2));
        if (block === "wrong-memory") return new WebAssembly.Module(workerWasm(0, 0));
      }
      return command;
    }},
    fetch:async (path, options = {}) => {
      const {signal} = options;
      if (path === "/pkg/cavetto_spidermonkey.wasm") {
        const response = hooks.engine?.(signal);
        if (response) return response;
      }
      if (path === "/welcome.xml" || path.startsWith("/apps/")) {
        const response = hooks.resource?.(path, options);
        if (response) return response;
      }
      if (block === "engine-error") {
        if (path.includes("spidermonkey")) throw Error("missing engine");
        return new Promise((_, reject) => signal.addEventListener("abort", () => {
          step("cancel-download");
          reject(signal.reason);
        }, {once:true}));
      }
      return {path, ok:true, text:() => "", json:() => ({
        manifest:JSON.stringify({artifact_id:"shell:release"}), source:"",
      })};
    },
    Worker:class extends EventTarget {
      constructor() {
        super();
        hooks.createWorker?.();
      }
      postMessage({text, boot, mode, key, mailbox, bytes}) {
        if (mode === 2) hooks.verifyCatalog?.(bytes, key);
        if (boot) {
          vmWorker = this;
          this.mailbox = mailbox;
          this.storage = boot.storage;
          if (block === "provider-boot" || block === "workspace-boot") return;
        }
        this.operation = mode || (key ? "verify" : text === "feed" ? "feed" : undefined);
        if (this.operation) {
          step("begin-" + this.operation);
          workers.set(this.operation, this);
        } else this.onmessage({data:boot ? turn : []});
      }
      terminate() {
        if (this.mailbox) step("stop-vm");
        if (this.operation) {
          step("cancel-" + this.operation);
          workers.delete(this.operation);
        }
      }
    },
  });
  let wake, openProvider;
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
    parse_local_epub() {}, preview_local_opml() {}, export_local_opml() {},
    cavetto_web_validate_batches:() => step("validate"),
    cavetto_web_snapshot() {
      if (block === "snapshot-panic") window.dispatchEvent(new Event("runepanic"));
      return "{}";
    },
    cavetto_web_commit_batch:() => step("commit"),
    cavetto_web_start() {
      step("start");
      if (block === "error") throw Error("invalid viewport");
    },
  });
  stub("files-webdav", {filesWebDAV:null});
  stub("reader-feed", {siteFeed:() => null});
  stub("app-catalog", {appCatalog:hooks.appCatalog ?? (() => null)});
  stub("reader-session", {registerSiteFeed:null});
  stub("package-review", {packageReview:(_store, _digest, bindings) => bindings});
  stub("cavetto-image-sharing", {createImageShareAdapter:null});
  stub("cavetto-files-sharing", {readBoardFiles:null, prepareBoardShare:null, prepareBoardRemoval:null, sharedTextOrdinal:null, filesBoardMessage:null});
  stub("cavetto-local-file", {fileGesture() {}, trackFileGestures() {}});
  stub("cavetto-foundation", {async foundation(_boot, _open, notify, _validate, resources) {
    wake = notify;
    openProvider = _open;
    siteResources = resources;
    readFeed = () => resources.parseFeed("feed", AbortSignal.timeout(6500));
    if (block === "workspace-boot") await _open(_boot);
    await step(block === "pending-close" ? block : "prepare");
    return {
      initial:turn, mediaFrame:() => step("frame"),
      saving() { step("saving"); return false; },
      checkpoint:() => step("checkpoint"),
      close() {
        step("close");
        if (block === "close" || block === "pending-close") return closing.promise;
      },
      async poll() { await step("poll"); return turn; },
      async dispatch() {
        if (block === "recovery") throw Error("provider stopped");
        await step("action");
        return turn;
      },
      async recoverStopped() { await step("recovery"); return turn; },
    };
  }});
  const load = name => {
    const module = modules.get(name);
    assert.ok(module, name);
    return module;
  };
  const options = {context, initializeImportMeta(meta) { meta.url = web.href; },
    importModuleDynamically:async name => load(name)};
  modules.set("./cavetto-wasi.js", new vm.SourceTextModule(wasi, options));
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
  return {get, calls, timers, window, resources:siteResources, resume:delay.resolve,
    vmWorker:() => vmWorker, lastDelay:() => lastDelay,
    wake:() => wake(), readFeed:() => readFeed(),
    reply:(name, data) => workers.get(name).onmessage({data}),
    openProvider:(bundle = {manifest:JSON.stringify({artifact_id:"shell:release"})}, options) =>
      openProvider(bundle, options),
    module:command, engine:load("./cavetto-spidermonkey.js").namespace.prepareEngine,
    Coordinator:load("./cavetto-spidermonkey.js").namespace.SpiderMonkeyWorker,
    expirePreparation:() => preparation.abort(Error("preparation expired")),
    timeout:() => download.abort(), finish:closing.resolve, failClose:closing.reject,
    count:name => calls.filter(value => value === name).length,
    fire:name => window.dispatchEvent(new Event(name)),
    failOn:name => { fault = name; },
    frame:(revision = 4) => window.__cavettoWebHostOnFrame(1n, revision, true),
    click:() => window.__cavettoWebHostOnEvents("[]", {
      resolve() { step("resolve"); return '[{"scene_revision":4}]'; },
      free() { step("free"); },
    }),
  };
}
