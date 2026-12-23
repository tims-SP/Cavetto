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
const review = between(foundation, "  function readerVisible()", "  async function readSelection(selection)");
const registration = between(foundation, '    if (profile === "release" && !boot.installation && canOpenFeed && identities["feed-reader"]', "    bindBooksRead");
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
  setAttribute() {}
  showModal() { this.open = true; }
  close() { this.open = false; this.dispatchEvent(new Event("close")); }
  remove() { this.removed = true; }
  click(trusted = true) {
    const event = new Event("click");
    Object.defineProperties(event, {isTrusted:{value:trusted}, button:{value:0}});
    this.dispatchEvent(event);
  }
}

function workspace({ declared = true, reads = [], parses = [] } = {}) {
  const body = new Element();
  const document = Object.assign(new EventTarget(), {
    body, createElement:() => new Element(), visibilityState:"visible",
  });
  const lifetime = new AbortController();
  const xml = sourceId => "<rss version='2.0'><channel><title>" + sourceId + "</title></channel></rss>";
  class Source extends File {
    arrayBuffer() {
      reads.push(this.name);
      return super.arrayBuffer();
    }
  }
  const declaration = declared ? {version:1, sources:["a","b"].map(sourceId => ({
    sourceId, version:"1", file:new Source([xml(sourceId)], sourceId + ".rss"),
  }))} : undefined;
  const window = new EventTarget();
  const readerResourceReview = vm.runInNewContext(consent + "\nlocalReaderReview(declaration, lifetime)", {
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
    library:new Proxy({}, {get(_storage, operation) { throw Error("Unexpected storage access: " + String(operation)); }}),
    fetch() { throw Error("This fixture must remain offline"); },
    resources:{readerResourceReview, async parseFeed(raw, signal) {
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
    checkedArticles, review, registration,
    "({updateReader, applyReaderReview, pollReaderReview, cancelReaderReview})",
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
    button(index) { return dialog()?.children.at(-1).children[index]; },
    stop() { host.cancelReaderReview(); lifetime.abort(); },
  };
}

test("no trusted registration leaves legacy reading state available", async () => {
  const app = workspace({declared:false});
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
  const app = workspace();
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

  const fresh = workspace({reads:app.reads, parses:app.parses});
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
  const app = workspace();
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
  const app = workspace();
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
