import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import vm from "node:vm";
import { Worker } from "node:worker_threads";

// Exercise the production gate and coordinator routines in memory. The DOM,
// parser, publication and durable-state boundaries are instrumented, so the
// suite makes no network request and does not stand in for a painted site.
function input(path, stagedName) {
  return readFileSync(process.env.CAVETTO_D08_INPUTS
    ? join(process.env.CAVETTO_D08_INPUTS, stagedName)
    : new URL("../../" + path, import.meta.url), "utf8");
}

function between(source, first, next) {
  const start = source.indexOf(first);
  const end = source.indexOf(next, start + first.length);
  assert.ok(start >= 0 && end > start, "missing production scope: " + first);
  return source.slice(start, end);
}

const application = input("platforms/web/site/application.js", "application.js");
const foundation = input("platforms/web/cavetto-foundation.js", "foundation.js");
const localFiles = input("platforms/web/cavetto-local-file.js", "local-file.js");
const { readLocalFeed } = await import("data:text/javascript;base64," + Buffer.from(localFiles).toString("base64"));
const consent = between(application, "const homeReadError", "// Bind once per live app generation");
const checkedArticles = between(foundation, "async function checkedArticles(records)", "// Private to Foundation.");
const review = between(foundation, "  const reviewPicker", "  async function readSelection(selection)");
const select = between(foundation, "  async function readSelection(selection)", "  async function pollBookScan()");
const poll = between(foundation, "  async function poll() {", "  async function loadShellBundle");
const unmount = between(foundation,
  "    if (!mounted.includes(1)) {\n      const reviewCancelled", "    if (boardEditing) {");
const registration = between(foundation, '    if (profile === "release" && !boot.installation && canOpenFeed && identities["feed-reader"]', "    bindBooksRead");
const launch = application.slice(application.indexOf("export async function launch(")).replace("export ", "");
const sha = value => createHash("sha256").update(value).digest("hex");
const feature = Array.from(Buffer.from("parse_local_feed"));
const hostModule = new WebAssembly.Module(Uint8Array.of(
  0, 97, 115, 109, 1, 0, 0, 0, 1, 4, 1, 96, 0, 0, 3, 2, 1, 0,
  7, feature.length + 4, 1, feature.length, ...feature, 0, 0, 10, 4, 1, 2, 0, 11,
));
const local = [
  {id:"local-a", title:"Old local A", pages:["A page one", "A page two"]},
  {id:"local-b", title:"Old local B", pages:["B page one"]},
];
const progress = {id:local[0].id, page:1};
const opmlCatalog = {version:1, entries:[
  {title:"A", url:"https://a.invalid/rss"},
  {title:"B", url:"https://b.invalid/rss"},
]};

class Element extends EventTarget {
  children = [];
  style = {};
  append(...children) { this.children.push(...children); }
  appendChild(child) { this.append(child); }
  setAttribute() {}
  removeAttribute() {}
  showModal() { this.open = true; }
  close() { this.open = false; this.dispatchEvent(new Event("close")); }
  remove() { this.removed = true; }
  click(trusted = true) {
    const event = new Event("click");
    Object.defineProperties(event, {isTrusted:{value:trusted}, button:{value:0}});
    this.dispatchEvent(event);
  }
}

function documentFixture() {
  const body = new Element();
  return Object.assign(new EventTarget(), {
    body, createElement:() => new Element(), visibilityState:"visible",
  });
}

async function launchFixture(document, window, readerSources, supported, siteStart) {
  // Run the public launcher. Intercept only the asset/engine boundaries and
  // the Rune Worker constructor, whose resource argument is then used by the
  // real coordinator routines below.
  let resources;
  const wasm = Object.assign(Object.create(WebAssembly), {compileStreaming:async () => hostModule});
  const checkedAsset = path => assert.equal(path, "/pkg/cavetto_rune_web_host_bg.wasm");
  const state = {
    document, window, self:window, top:window, isSecureContext:supported,
    File, Worker, HTMLDialogElement:Element, AbortController, AbortSignal,
    TextDecoder, TextEncoder, WebAssembly:wasm, crypto, performance,
    setTimeout:(callback, delay) => setTimeout(callback, delay).unref(), clearTimeout, queueMicrotask,
    asset:checkedAsset, prepareEngine:async () => {}, init:async () => {},
    parse_local_feed() {}, navigator:{platform:"Linux", vendor:"", userActivation:{isActive:true}},
    cavetto_web_snapshot:() => "{}", cavetto_web_start() {}, innerWidth:800, innerHeight:600,
    CavettoCaptions:{},
    boardShareConfirmation:() => () => { throw Error("Unexpected Board share"); },
    homeFileReadGate:() => () => { throw Error("Unexpected Home read"); },
    createImageShareAdapter() { throw Error("Unexpected Images call"); },
    SpiderMonkeyWorker:class {
      constructor(_validate, _media, published) { resources = published; }
      mediaFrame() {}
      postMessage(command) {
        assert.equal(command.type, "init");
        this.onmessage({data:{type:"ready", proof:{instances:8, revision:1}}});
        window.__cavettoWebHostOnFrame(1, 1, true);
      }
    },
    warn(message) { throw Error(message); },
    fail() {},
    readerSources, resources:{},
    hostModule:undefined,
  };
  const applicationSource = [localFiles.replace(/^export /gm, ""), consent, launch].join("\n");
  if (siteStart) {
    await startSiteFixture(state, applicationSource);
  } else {
    await vm.runInNewContext(applicationSource + "\nlaunch(warn, fail, readerSources)", state);
  }
  return resources;
}

async function startSiteFixture(state, applicationSource) {
  const source = readFileSync(new URL("../../platforms/web/site/start.js", import.meta.url), "utf8");
  const ready = Promise.withResolvers();
  const startup = new Element();
  startup.setAttribute = name => {
    if (name === "hidden") ready.resolve();
  };
  const status = new Element();
  Object.defineProperty(status, "textContent", {set:message => ready.reject(new Error(message))});
  const registration = Object.assign(new EventTarget(), {
    active:Object.assign(new EventTarget(), {state:"activated"}),
  });
  Object.assign(state.navigator, {
    locks:{request:async (name, options, run) => {
      assert.equal(name, "cavetto-web-workspace");
      assert.equal(options.ifAvailable, true);
      await run({});
    }},
    storage:{getDirectory() {}},
    serviceWorker:{register:async path => {
      assert.equal(path, "/offline.js");
      return registration;
    }},
  });
  const elements = new Map([["#startup", startup], ["#status", status]]);
  state.document.querySelector = selector => {
    if (!elements.has(selector)) elements.set(selector, new Element());
    return elements.get(selector);
  };
  const context = vm.createContext({
    ...state, HTMLElement:Element, crossOriginIsolated:true, SharedArrayBuffer,
    fetch() { throw Error("The startup fixture must remain offline"); },
  });
  const application = new vm.SourceTextModule(applicationSource + "\nexport { launch };", {context});
  await application.link(() => assert.fail("Unexpected application dependency"));
  await application.evaluate();
  const entry = new vm.SourceTextModule(source, {
    context, identifier:"start.js",
    importModuleDynamically:async specifier => {
      assert.equal(specifier, "./application.js");
      return application;
    },
  });
  await entry.link(() => assert.fail("Unexpected startup dependency"));
  await entry.evaluate();
  await ready.promise;
}

async function workspace({
  declared = true, reads = [], parses = [], publicLaunch = false, supported = true, siteStart = false,
} = {}) {
  const document = documentFixture();
  const body = document.body;
  const lifetime = new AbortController();
  const xml = sourceId => "<rss version='2.0'><channel><title>" + sourceId + "</title></channel></rss>";
  class Source extends File {
    arrayBuffer() {
      reads.push(this.name);
      return super.arrayBuffer();
    }
  }
  const declaration = declared ? (publicLaunch ? {version:1, selection:"local-file"} : {version:1, sources:["a","b"].map(sourceId => ({
    sourceId, version:"1", file:new Source([xml(sourceId)], sourceId + ".rss"),
  }))}) : undefined;
  const window = new EventTarget();
  const useLauncher = publicLaunch || siteStart;
  const launchResources = useLauncher ? await launchFixture(document, window, declaration, supported, siteStart) : {};
  const readerResourceReview = useLauncher ? launchResources.readerResourceReview :
    vm.runInNewContext(consent + "\nlocalReaderReview(declaration, lifetime)", {
    declaration, lifetime:lifetime.signal, document, window, self:window, top:window, isSecureContext:true,
    File, Worker, WebAssembly, hostModule, HTMLDialogElement:Element, AbortController, AbortSignal, readLocalFeed,
  });

  let payload;
  const boardWrites = [];
  const context = {
    AbortController, AbortSignal, TextEncoder, crypto, performance, digest:sha,
    profile:"release", boot:{}, canOpenFeed:true, identities:{"feed-reader":{}},
    vms:[undefined,{signal:lifetime.signal}], stopped:() => false, companionFor:() => null,
    section:"home", active:1, closed:false, task:null, entries:new Map(local.map(reader => [reader.id,{reader}])),
    progress, feedSource:"local", feedRevision:3, feedTask:null, opmlTask:null, opmlBusy:false, feedStatus:"",
    canOpenOpml:true, opmlCatalog, opmlPreview:null, opmlUnavailable:false, opmlStatus:"",
    async state(owner, value) {
      if (owner === 2) boardWrites.push(value);
      assert.equal(owner, 1, "review must publish to Reader");
      payload = structuredClone(value);
    },
    publish:async () => ({}), wake() {},
    skin:"columns", boardSharingChanged:false, filesPreviewChanged:false, epubImport:null,
    pollBookScan:async () => false, catalogChanged:false, playbackChanged:false,
    player:{pending:false}, observe:() => false,
    library:new Proxy({}, {get(_storage, operation) { throw Error("Unexpected storage access: " + String(operation)); }}),
    fetch() { throw Error("This fixture must remain offline"); },
    resources:{...launchResources, readerResourceReview, async parseFeed(raw, signal) {
      signal.throwIfAborted();
      parses.push(raw);
      const sourceId = ["a","b"].find(id => xml(id) === raw);
      assert.ok(sourceId, "unknown file reached parser");
      const title = "Refreshed " + sourceId;
      const pages = ["Synthetic content"];
      const text = title + "\n\n" + pages[0] + "\n";
      return [{text, reader:{id:sha(text), title, pages}}];
    }},
  };
  const host = vm.runInNewContext([
    "let readerReviewProvider, readerReview, readerSaveBusy; const readerReviewSources = new Map();",
    checkedArticles, review, select, poll, registration,
    "async function unmountReader(mounted) { section = 'apps';", unmount, "}",
    "({updateReader, applyReaderReview, pollReaderReview, cancelReaderReview, selectFeed, poll, unmountReader})",
  ].join("\n"), context);
  function action(id, type, requestId) {
    const suffix = type === "review_subscription" ? "review" : "cancel";
    return host.applyReaderReview(1, {action:type, sourceId:id, requestId},
      [{phase:"target", event_type:"click", public_id:`reader-online-${id}-${suffix}`}], () => true);
  }
  function dialog() {
    return body.children.find(child => child.open && !child.removed);
  }
  return {
    host, reads, parses, action, dialog, boardWrites,
    phase:id => payload.feed.resourceReview?.sources.find(source => source.sourceId === id),
    row:id => payload.feed.onlineSubscriptions?.sources.find(source => source.sourceId === id),
    input:() => payload,
    chooser() { return body.children.find(child => child.type === "file" && !child.removed); },
    choose(sourceId) {
      const chooser = this.chooser();
      assert.ok(chooser, "a chooser must be open");
      chooser.files = [new Source([xml(sourceId)], sourceId + ".rss")];
      chooser.dispatchEvent(new Event("change"));
    },
    button(index) { return dialog()?.children.at(-1).children[index]; },
    stop() {
      host.cancelReaderReview();
      lifetime.abort();
      window.dispatchEvent(new Event("runepanic"));
      if (siteStart) window.dispatchEvent(new Event("pagehide"));
    },
  };
}

test("no trusted registration leaves legacy reading state available", async () => {
  const app = await workspace({declared:false});
  await app.host.updateReader();
  assert.equal(app.input().feed.resourceReview, undefined);
  assert.equal(app.input().feed.onlineSubscriptions, undefined);
  assert.deepEqual(app.input().feed.opml.catalog, opmlCatalog);
  assert.deepEqual(app.input().articles, local);
  assert.deepEqual(app.input().progress, progress);
  assert.deepEqual(app.reads, []);
  await assert.rejects(app.action("a","review_subscription"), /registered source action/);
  app.stop();
});

test("decline and cancel read nothing; cold reopen needs fresh approval", async () => {
  const app = await workspace();
  await app.host.updateReader();
  const b = app.row("b");
  assert.equal(app.input().feed.resourceReview.version, 1);
  assert.equal(app.input().feed.onlineSubscriptions.available, false);

  await app.action("a","review_subscription");
  assert.equal(app.phase("a").phase, "reviewing");
  assert.deepEqual(app.reads, []);
  app.button(0).click();
  await setImmediate();
  await app.host.pollReaderReview();
  assert.equal(app.phase("a").phase, "declined");
  assert.deepEqual(app.reads, []);

  await app.action("a","review_subscription");
  app.button(1).click(false);
  assert.ok(app.dialog(), "synthetic click cannot approve");
  app.button(1).click();
  await setImmediate();
  await app.host.pollReaderReview();
  assert.equal(app.phase("a").phase, "refreshing");
  assert.deepEqual(app.reads, []);
  await app.action("a","cancel_subscription_refresh",app.phase("a").requestId);
  await app.host.pollReaderReview();
  assert.equal(app.phase("a").phase, "idle");
  assert.equal(app.row("a").refresh, "cancelled");
  assert.deepEqual(app.row("b"), b);
  assert.deepEqual(app.input().articles, local);
  assert.deepEqual(app.input().progress, progress);
  assert.deepEqual(app.input().feed.opml.catalog, opmlCatalog);
  assert.deepEqual(app.boardWrites, []);
  assert.deepEqual(app.reads, []);
  assert.deepEqual(app.parses, []);
  app.stop();

  const fresh = await workspace({reads:app.reads, parses:app.parses});
  await fresh.host.updateReader();
  await fresh.host.pollReaderReview();
  assert.equal(fresh.dialog(), undefined);
  assert.deepEqual(fresh.reads, []);
  assert.equal(fresh.phase("a").phase, "idle");
  await fresh.action("a","review_subscription");
  assert.ok(fresh.dialog());
  assert.deepEqual(fresh.reads, []);
  fresh.dialog().dispatchEvent(new Event("cancel",{cancelable:true}));
  await setImmediate();
  await fresh.host.pollReaderReview();
  assert.equal(fresh.phase("a").phase, "idle");
  assert.deepEqual(fresh.reads, []);
  assert.deepEqual(fresh.parses, []);
  fresh.stop();
});

test("approval reads and parses only the selected local file once", async () => {
  const app = await workspace();
  await app.host.updateReader();
  const b = app.row("b");
  await app.action("a","review_subscription");
  app.button(1).click();
  await setImmediate();
  await app.host.pollReaderReview();
  assert.equal(app.phase("a").phase, "refreshing");
  assert.deepEqual(app.reads, []);
  await app.host.pollReaderReview();
  await setImmediate();
  await app.host.pollReaderReview();
  await app.host.pollReaderReview();
  assert.deepEqual(app.reads, ["a.rss"]);
  assert.equal(app.parses.length, 1);
  assert.equal(app.row("a").refresh, "succeeded");
  assert.equal(app.row("a").articles[0].title, "Refreshed a");
  assert.deepEqual(app.row("b"), b);
  assert.deepEqual(app.input().articles, local);
  assert.deepEqual(app.input().progress, progress);
  assert.deepEqual(app.boardWrites, []);
  app.stop();
});

test("declining A preserves a previously reviewed B without a second read", async () => {
  const app = await workspace();
  await app.host.updateReader();
  await app.action("b","review_subscription");
  app.button(1).click();
  await setImmediate();
  await app.host.pollReaderReview();
  await app.host.pollReaderReview();
  await setImmediate();
  await app.host.pollReaderReview();
  const b = app.row("b");
  assert.equal(b.articles[0].title, "Refreshed b");
  assert.deepEqual(app.reads, ["b.rss"]);
  await app.action("a","review_subscription");
  app.button(0).click();
  await setImmediate();
  await app.host.pollReaderReview();
  assert.equal(app.phase("a").phase, "declined");
  assert.deepEqual(app.reads, ["b.rss"]);
  assert.equal(app.parses.length, 1);
  assert.deepEqual(app.row("b"), b);
  assert.deepEqual(app.input().articles, local);
  assert.deepEqual(app.input().progress, progress);
  assert.deepEqual(app.boardWrites, []);
  app.stop();
});

async function registerFromPicker(app, id) {
  await app.host.selectFeed(() => true);
  assert.ok(app.chooser());
  app.choose(id);
  await setImmediate();
  await app.host.poll();
  const row = app.input().feed.onlineSubscriptions.sources.find(source => source.title === id + ".rss");
  assert.ok(row, "the picker must register the selected source");
  assert.equal(row.revision, null);
  return row.sourceId;
}

test("public launch separates missing picker authority from the ordinary legacy launch", async () => {
  const legacy = await workspace({publicLaunch:true, declared:false});
  await legacy.host.updateReader();
  assert.equal(legacy.input().feed.canOpen, true);
  assert.equal(legacy.input().feed.resourceReview, undefined);
  assert.deepEqual(legacy.input().articles, local);
  assert.deepEqual(legacy.input().progress, progress);
  assert.deepEqual(legacy.reads, []);
  legacy.stop();

  const unavailable = await workspace({publicLaunch:true, supported:false});
  await unavailable.host.updateReader();
  assert.equal(unavailable.input().feed.canOpen, false);
  assert.equal(unavailable.input().feed.resourceReview, undefined);
  assert.match(unavailable.input().feed.notice, /review is unavailable/);
  await unavailable.host.selectFeed(() => true);
  assert.equal(unavailable.chooser(), undefined);
  await assert.rejects(unavailable.action("a","review_subscription"), /registered source action/);
  assert.deepEqual(unavailable.reads, []);
  unavailable.stop();
});

test("public picker registers A and B without reading; Allow once consumes only A", async () => {
  const app = await workspace({publicLaunch:true});
  await app.host.updateReader();
  assert.equal(app.input().feed.canOpen, true);
  assert.deepEqual(app.input().feed.resourceReview.sources, []);

  await app.host.selectFeed(() => false);
  await setImmediate();
  await app.host.poll();
  assert.equal(app.chooser(), undefined);
  assert.deepEqual(app.input().feed.resourceReview.sources, []);

  const a = await registerFromPicker(app, "a");
  const b = await registerFromPicker(app, "b");
  assert.notEqual(a, b);
  const untouchedB = app.row(b);
  assert.deepEqual(app.reads, []);
  assert.deepEqual(app.parses, []);
  assert.match(app.input().feed.status, /Choose Review access/);
  assert.deepEqual(app.input().articles, local);
  assert.deepEqual(app.input().progress, progress);
  await app.action(a,"review_subscription");
  assert.ok(app.dialog());
  assert.deepEqual(app.reads, []);
  app.button(1).click();
  await setImmediate();
  await app.host.poll();
  assert.equal(app.phase(a).phase, "refreshing");
  assert.deepEqual(app.reads, []);
  await app.host.poll();
  await setImmediate();
  await app.host.poll();
  await app.host.poll();
  assert.deepEqual(app.reads, ["a.rss"]);
  assert.equal(app.parses.length, 1);
  assert.equal(app.row(a).articles[0].title, "Refreshed a");
  assert.deepEqual(app.row(b), untouchedB);
  assert.deepEqual(app.boardWrites, []);
  app.stop();
});

test("picker cancellation, source switch and a cold launcher retire old approvals", async () => {
  const app = await workspace({publicLaunch:true});
  await app.host.updateReader();
  await app.host.selectFeed(() => true);
  app.chooser().dispatchEvent(new Event("cancel"));
  await setImmediate();
  await app.host.poll();
  assert.deepEqual(app.input().feed.resourceReview.sources, []);

  const a = await registerFromPicker(app, "a");
  const b = await registerFromPicker(app, "b");
  await app.action(a,"review_subscription");
  const staleApproval = app.button(1);
  staleApproval.click();
  await setImmediate();
  await app.host.poll();
  assert.equal(app.phase(a).phase, "refreshing");
  await app.action(b,"review_subscription");
  staleApproval.click();
  app.button(0).click();
  await setImmediate();
  await app.host.poll();
  assert.equal(app.row(a).refresh, "cancelled");
  assert.equal(app.phase(b).phase, "declined");
  assert.deepEqual(app.reads, []);

  // Leave Reader after selection but before the host consumes registration.
  await app.host.selectFeed(() => true);
  app.choose("a");
  await setImmediate();
  await app.host.unmountReader([]);
  await app.host.poll();
  assert.equal(app.input().feed.resourceReview.sources.length, 2);
  assert.deepEqual(app.reads, []);
  assert.deepEqual(app.parses, []);
  app.stop();

  const fresh = await workspace({publicLaunch:true, reads:app.reads, parses:app.parses});
  await fresh.host.updateReader();
  await fresh.host.poll();
  assert.deepEqual(fresh.input().feed.resourceReview.sources, []);
  assert.deepEqual(fresh.reads, []);
  await assert.rejects(fresh.action(a,"review_subscription"), /registered source action/);
  const newA = await registerFromPicker(fresh, "a");
  assert.notEqual(newA, a);
  assert.deepEqual(fresh.reads, []);
  await fresh.action(newA,"review_subscription");
  assert.ok(fresh.dialog());
  assert.deepEqual(fresh.reads, []);
  assert.deepEqual(fresh.input().articles, local);
  assert.deepEqual(fresh.input().progress, progress);
  fresh.stop();
});

test("site startup enables local registration and each refresh requires its own approval",
  {timeout:5000}, async t => {
    const app = await workspace({siteStart:true, declared:false});
    t.after(() => app.stop());
    await app.host.updateReader();
    assert.equal(app.input().feed.resourceReview?.version, 1);
    assert.deepEqual(app.input().feed.resourceReview.sources, []);
    const source = await registerFromPicker(app, "a");
    assert.deepEqual(app.reads, []);
    assert.deepEqual(app.parses, []);

    await app.action(source, "review_subscription");
    assert.ok(app.dialog());
    const allow = app.button(1);
    assert.equal(allow.textContent, "Allow once");
    allow.click();
    await setImmediate();
    await app.host.poll();
    await app.host.poll();
    await setImmediate();
    await app.host.poll();
    const saved = app.row(source);
    assert.equal(saved.refresh, "succeeded");
    assert.equal(saved.authorization, "unauthorized");
    assert.deepEqual(app.reads, ["a.rss"]);
    assert.equal(app.parses.length, 1);

    await app.action(source, "review_subscription");
    assert.equal(app.phase(source).phase, "reviewing");
    assert.ok(app.dialog());
    allow.click();
    await setImmediate();
    await app.host.poll();
    assert.equal(app.phase(source).phase, "reviewing");
    assert.deepEqual(app.reads, ["a.rss"]);
    app.button(0).click();
    await setImmediate();
    await app.host.poll();
    assert.equal(app.phase(source).phase, "declined");
    assert.deepEqual(app.row(source).articles, saved.articles);
    assert.deepEqual(app.reads, ["a.rss"]);
    assert.equal(app.parses.length, 1);
  });
