import assert from "node:assert/strict";
import {getEventListeners} from "node:events";
import {readFile} from "node:fs/promises";
import test from "node:test";
import {setImmediate} from "node:timers/promises";
import vm from "node:vm";
import {open} from "./web-application.mjs";
import {workerWasm} from "./web-worker-fixture.mjs";
import * as storage from "../../platforms/web/site/app-storage.js";

// Exercise the signed-app dialog and the site's actual Worker bindings.
// Supply an already verified entry and one completed iframe draw.
async function installedApp(page, policy = "granted", writeBusiness, mount = view => queueMicrotask(view.onload)) {
  const id = "org.example.notes", publisher = "a".repeat(64), digest = "b".repeat(64);
  const info = {id, publisher, digest, name:"Notes", version:1, capabilities:["storage.app"]};
  const installation = crypto.randomUUID();
  const active = {version:1, slot:"a", digest, epoch:7, revision:4, frame:1, storage:policy};
  const record = {schema:1, id, publisher, installation, publicKey:Array(32).fill(0),
    highest:1, digest, state:"stable", active, candidate:null};
  const store = {writeBusiness, read:async () => structuredClone(record), load:async () => new ArrayBuffer(65),
    readBusiness:async () => ({id, publisher, installation, digest, epoch:7, values:{}})};
  const item = {...info, label:info.name, enabled:true};
  const close = new EventTarget(), dialog = new EventTarget();
  dialog.showModal = () => { dialog.open = true; };
  dialog.close = () => { dialog.open = false; };
  let frame, session;
  dialog.querySelector = name => name === "#installed-close" ? close : name === "iframe" ? frame :
    name === '[role="status"]' ? {after(view) { frame = view; mount(view); }} : new EventTarget();
  const document = {querySelector:() => dialog, createElement:() => ({
    async paintTrial(_module, _epoch, _batches, _revision, current) { session = current; return 1; },
    scrollIntoView() {}, remove() {},
  })};
  let released = 0;
  const locks = {async request(name, _, run) {
    assert.equal(name, "cavetto-package-selection");
    try { await run(); } finally { released++; }
  }};
  const window = page.window;
  const context = vm.createContext({window, self:window, top:window, document, navigator:{locks},
    AbortController, AbortSignal, ArrayBuffer, Uint8Array, crypto});
  const modules = {
    "./cavetto-local-file.js":{chooseLocalFile:null}, "./app-storage.js":storage,
    "./apps/releases.js":{reviewFont:null}, "./verify-app.js":{loadApprovedEntry:async () => ({info})},
  };
  const url = new URL("../../platforms/web/site/package-review.js", import.meta.url);
  const module = new vm.SourceTextModule(await readFile(url, "utf8"), {context});
  await module.link(name => new vm.SyntheticModule(Object.keys(modules[name]), function() {
    for (const [key, value] of Object.entries(modules[name])) this.setExport(key, value);
  }, {context}));
  await module.evaluate();
  const bindings = page.resources.packageReview(store, null, page.openProvider);
  const review = module.namespace.packageReview(store, null, bindings);
  review.installed.push(item);
  return {item, review, close:() => close.dispatchEvent(new Event("click")), released:() => released,
    dispatch:events => session.dispatch(events)};
}

// Exercise the disposable iframe's callbacks with generated Rune bindings
// represented by one drawable scene. The parent stays open throughout.
async function trialView(initializing, {
  rejectBatch, scene = {type:"text", text:"visible"}, plainTextRuns, animation,
  root = {instanceId:"scene:1:rev:2", bounds:{x:1, y:1, width:8, height:8}},
} = {}) {
  const window = new EventTarget();
  const frameElement = {isConnected:true, contentWindow:window, getBoundingClientRect:() => ({left:0, top:0})};
  const context = vm.createContext({
    window, frameElement, innerWidth:64, innerHeight:64,
    requestAnimationFrame:animation?.request ?? queueMicrotask, cancelAnimationFrame:animation?.cancel,
    addEventListener:window.addEventListener.bind(window), removeEventListener:window.removeEventListener.bind(window),
    document:{body:{style:{}}, visibilityState:"visible", querySelector:() => ({})},
    parent:{document:{elementFromPoint:() => frameElement}},
  });
  frameElement.contentDocument = context.document;
  let revision = 0;
  const bindings = {
    default:() => initializing, cavetto_web_start() {}, cavetto_web_validate_batches() {},
    cavetto_web_commit_batch:() => {
      revision++;
      return JSON.stringify({ok:revision !== rejectBatch, nodeCount:1, sceneRevision:revision});
    },
    cavetto_web_snapshot:tree => JSON.stringify({
      frameSeq:tree ? animation?.seq ?? 1 : 0, generation:42, sceneRevision:revision,
      sceneSnapshot:scene, gcp:{root}, plainTextRuns,
    }),
  };
  const url = new URL("../../platforms/web/site/trial-view.js", import.meta.url);
  const view = new vm.SourceTextModule(await readFile(url, "utf8"), {context});
  await view.link(() => new vm.SyntheticModule(Object.keys(bindings), function() {
    for (const [key, value] of Object.entries(bindings)) this.setExport(key, value);
  }, {context}));
  await view.evaluate();
  return {window, frameElement, paint:(session, signal) => frameElement.paintTrial(null, 42, [[], []], 2, session, signal),
    revision:() => revision};
}

export function siteWorkerTests() {
  test("Reader preserves field markers and trims the same whitespace as native exports", async () => {
    // Atom content and href after the shared parser, before export and pagination.
    const story = {id:"a", title:"Tea", link:"https://example.org/", text:"茶".repeat(320)};
    const other = {...story, id:"b", text:"\ufeff" + story.text};
    let result;
    const self = {postMessage(value) { result = structuredClone(value); }};
    const context = vm.createContext({self, WebAssembly, TextEncoder, crypto});
    const url = new URL("../../platforms/web/site/reader.js", import.meta.url);
    const worker = new vm.SourceTextModule(await readFile(url, "utf8"), {context});
    await worker.link(() => new vm.SyntheticModule(["default", "parse_local_feed"], function() {
      this.setExport("default", () => {});
      this.setExport("parse_local_feed", () => JSON.stringify([story, other]));
    }, {context}));
    await worker.evaluate();
    const data = {module:new WebAssembly.Module(workerWasm()), text:"feed"};
    await self.onmessage({data});
    assert.equal(result?.length, 2);
    assert.equal(result[1].text, "Tea\nhttps://example.org/\n\n" + other.text + "\n");
    assert.deepEqual(result[1].reader.pages, [other.text.slice(0, 320), "茶"]);
    other.link = "\u0085" + story.link + "\u0085";
    other.text = "\u0085" + story.text + "\u0085";
    await self.onmessage({data});
    assert.equal(result, null, "matching exports are still duplicates despite different feed IDs");
  });

  test("page handoff waits for an installed app's pending private write", async () => {
    const page = await open();
    page.frame();
    const commit = Promise.withResolvers();
    let writing;
    const app = await installedApp(page, "granted", (_id, _installation, _slot, data) => {
      writing = data.values.note;
      return commit.promise;
    });
    app.review.launch(app.item);
    await setImmediate();
    const worker = page.vmWorker();
    const turn = assert.rejects(app.dispatch([{scene_revision:4}]), {name:"AbortError"});
    const reply = worker.onmessage({data:{capability:{id:"storage.app", scope:worker.storage.scope,
      sequence:1, action:"set", args:{key:"note", value:"pending"}}}});
    await setImmediate();
    assert.equal(writing, "pending");
    page.fire("pagehide");
    await setImmediate();
    assert.equal(page.count("stop-vm"), 1);
    assert.equal(app.released(), 0);
    assert.equal(page.count("release"), 0);
    commit.resolve();
    await Promise.all([turn, reply]);
    await setImmediate();
    assert.equal(app.released(), 1);
    assert.equal(page.count("release"), 1);
  });

  test("the opening deadline stops applying to a running editor", async () => {
    const page = await open();
    const startup = new AbortController();
    const vm = await page.openProvider(undefined, {signal:startup.signal});
    startup.abort();
    assert.equal(vm.signal.aborted, false);
    vm.close();
    assert.equal(page.count("stop-vm"), 1);
    page.fire("pagehide");
  });

  test("cancelling a trial without iframe pagehide retires a delayed Rune initialization", async () => {
    const init = Promise.withResolvers();
    const view = await trialView(init.promise);
    const trial = new AbortController();
    const proof = view.paint(undefined, trial.signal).then(() => "accepted", () => "rejected");
    trial.abort();
    init.resolve();
    assert.equal(await Promise.race([proof, setImmediate("pending")]), "rejected");
    assert.equal(view.revision(), 0);
  });

  test("trial stops at the first rejected batch even if the next batch could paint", async () => {
    const view = await trialView(undefined, {rejectBatch:1});
    const proof = view.paint().then(() => "accepted", () => "rejected");
    await setImmediate();
    view.window.__cavettoWebHostOnFrame(1n, 2n, true);
    assert.equal(await Promise.race([proof, setImmediate("pending")]), "rejected");
    assert.equal(view.revision(), 1);
  });

  test("trial uses painted bounds after a fade, independent of the initial opacity", async () => {
    const bounds = {x:1, y:1, width:8, height:8};
    for (const [opacity, painted] of [[0, true], [1, false], [0, false]]) {
      const scene = {type:"fragment", children:[{type:"element", name:"label", attrs:{opacity, text:"Note"}}]};
      // The fragment still has bounds. Rune omits the label's bounds when
      // transparent, even though its semantic visibility state stays true.
      const root = {bounds, children:[{states:{visible:true}, bounds:painted ? bounds : null}]};
      const view = await trialView(undefined, {scene, root});
      const proof = view.paint().then(() => "accepted", () => "rejected");
      await setImmediate();
      view.window.__cavettoWebHostOnFrame(1n, 2n, true);
      await setImmediate();
      view.window.dispatchEvent(new Event("pagehide"));
      assert.equal(await proof, painted ? "accepted" : "rejected");
    }
  });

  test("trial checks the latest draw even when Rune advances before every animation callback", async () => {
    for (const phase of ["draw", "abort", "empty", "replaced", "navigated"]) {
      const pending = new Map();
      let next = 0;
      const animation = {seq:1,
        request(fn) { const id = next++; pending.set(id, fn); return id; },
        cancel(id) { pending.delete(id); },
      };
      const view = await trialView(undefined, {animation});
      const trial = new AbortController();
      const proof = view.paint(undefined, trial.signal).catch(() => "rejected");
      await setImmediate();
      view.window.__cavettoWebHostOnFrame(1n, 2n, true);
      assert.equal(pending.size, 1);
      const tick = [...pending.keys()];
      if (phase === "abort") trial.abort();
      else {
        animation.seq = 2;
        view.window.__cavettoWebHostOnFrame(2n, phase === "replaced" ? 3n : 2n, phase !== "empty");
      }
      await setImmediate();
      if (phase === "navigated") view.frameElement.contentDocument = {};
      else if (phase !== "draw") assert.equal(pending.size, 0);
      for (const id of tick) {
        const check = pending.get(id);
        pending.delete(id);
        check?.();
      }
      await setImmediate();
      if (phase === "navigated") assert.equal(await Promise.race([proof, setImmediate("pending")]), "rejected");
      view.window.dispatchEvent(new Event("pagehide"));
      assert.equal(await proof, phase === "draw" ? 2 : "rejected");
      assert.equal(pending.size, 0);
    }
  });

  for (const [name, attrs, children, paints, plainTextRuns] of [
    ["button", {label:"", text:"ignored"}, [], false],
    ["text", {text:" ", label:"ignored"}, [], false],
    ["button", {label:"ignored"}, [{type:"comment"}], false],
    ["label", {text:"ignored"}, [{type:"element", name:"row"}], false],
    ["btn", {label:0}, [], true],
    ["text", {}, [{type:"comment"}, {type:"text", text:"visible"}], true, ["scene:1:rev:2"]],
  ]) {
    test("trial follows painted " + name + " text precedence " + JSON.stringify(attrs), async () => {
      const view = await trialView(undefined, {scene:{type:"element", name, attrs, children}, plainTextRuns});
      const proof = view.paint().then(() => "accepted", () => "rejected");
      await setImmediate();
      view.window.__cavettoWebHostOnFrame(1n, 2n, true);
      await setImmediate();
      view.window.dispatchEvent(new Event("pagehide"));
      assert.equal(await proof, paints ? "accepted" : "rejected");
    });
  }

  test("only a current plain text run can use the label's box, with comments omitted from GCP", async () => {
    const bounds = {x:1, y:1, width:8, height:8};
    const scene = {type:"element", name:"label", attrs:{width:8, height:8},
      children:[{type:"comment"}, {type:"text", text:"Note"}]};
    // The diagnostic Scene tree does not include text attributes. A hidden
    // child and an anonymous run both lack their own painted bounds.
    for (const [plainTextRuns, visible, painted, accepted] of [
      [[], false, false, false], [undefined, true, false, false],
      [["scene:1:rev:1"], true, false, false], [["scene:1:rev:2"], true, false, true],
      [[], true, true, true],
    ]) {
      const root = {instanceId:"scene:1:rev:2", bounds,
        children:[{instanceId:"scene:3:rev:2", states:{visible}, bounds:painted ? bounds : null}]};
      const view = await trialView(undefined, {scene, root, plainTextRuns});
      const proof = view.paint().then(() => "accepted", () => "rejected");
      await setImmediate();
      view.window.__cavettoWebHostOnFrame(1n, 2n, true);
      await setImmediate();
      view.window.dispatchEvent(new Event("pagehide"));
      assert.equal(await proof, accepted ? "accepted" : "rejected");
    }
  });

  for (const phase of ["verification", "provider-boot"]) {
    test("closing the installed app during " + phase + " promptly retires the Worker and unlocks selection", async () => {
      const page = await open(phase);
      page.frame();
      const app = await installedApp(page);
      const verifying = phase === "verification";
      if (verifying) app.review.reviewStorage(app.item);
      else app.review.launch(app.item);
      await setImmediate();
      if (verifying) assert.equal(page.count("begin-verify"), 1);
      else assert.ok(page.vmWorker()?.mailbox);
      assert.equal(app.released(), 0);
      app.close();
      await setImmediate();
      assert.equal(page.count(verifying ? "cancel-verify" : "stop-vm"), 1);
      assert.equal(app.released(), 1);
      assert.equal(app.item.access.state, "unavailable");
      assert.equal(page.timers.size, 0);
      page.fire("pagehide");
    });
  }

  for (const phase of ["error", "insert", "scroll", "close"]) {
    test("installed iframe ignores a late load after " + phase, async () => {
      const page = await open();
      let frame, load, paints = 0;
      const app = await installedApp(page, "granted", undefined, view => {
        frame = view;
        load = view.onload;
        if (phase === "error") view.onerror(new Event("error"));
        if (phase === "insert") throw Error("Cannot insert frame");
        if (phase === "scroll") view.scrollIntoView = () => { throw Error("Cannot scroll"); };
      });
      app.review.launch(app.item);
      await setImmediate();
      if (phase === "close") app.close();
      await setImmediate();
      assert.equal(app.released(), 1);
      assert.equal(page.count("stop-vm"), 1);
      frame.paintTrial = async () => ++paints;
      await load();
      assert.equal(paints, 0);
      assert.equal(typeof frame.paintTrial, "function", "the retired callback must not consume a new paint");
      assert.equal(frame.onload, null);
      assert.equal(frame.onerror, null);
      app.close();
      page.fire("pagehide");
    });
  }

  for (const closing of [false, true]) {
    test("installed iframe ignores duplicate load while painting before " + (closing ? "close" : "use"), async () => {
      const page = await open();
      const draw = Promise.withResolvers();
      let frame, load, signal;
      const app = await installedApp(page, "granted", undefined, view => {
        frame = view;
        load = view.onload;
        const paint = view.paintTrial;
        view.paintTrial = async (...args) => {
          signal = args[5];
          await draw.promise;
          return paint(...args);
        };
        queueMicrotask(load);
      });
      app.review.launch(app.item);
      await setImmediate();
      assert.equal(getEventListeners(signal, "abort").length, 1);
      await load();
      await setImmediate();
      assert.equal(app.released(), 0, "a duplicate load must not stop the painting app");
      if (closing) app.close();
      draw.resolve();
      await setImmediate();
      assert.equal(app.item.running, !closing);
      assert.equal(app.released(), closing ? 1 : 0);
      assert.equal(getEventListeners(signal, "abort").length, 0);
      assert.equal(frame.onload, null);
      assert.equal(frame.onerror, null);
      app.close();
      await setImmediate();
      assert.equal(app.released(), 1);
      page.fire("pagehide");
    });
  }

  for (const policy of ["granted", "denied"]) {
    test("closing a painted app keeps its verified " + policy + " access visible", async () => {
      const page = await open();
      const app = await installedApp(page, policy);
      app.review.launch(app.item);
      await setImmediate();
      assert.equal(app.item.running, true);
      assert.equal(app.released(), 0);
      app.close();
      await setImmediate();
      assert.equal(app.released(), 1);
      assert.equal(page.count("stop-vm"), 1);
      assert.equal(app.item.running, false);
      assert.equal(app.item.access.state, policy);
      page.fire("pagehide");
    });
  }

  for (const phase of ["initialization", "first draw"]) {
    test("leaving the trial iframe during " + phase + " rejects the proof", async () => {
      const init = Promise.withResolvers();
      const view = await trialView(init.promise);
      const proof = view.paint().then(() => "accepted", () => "rejected");
      if (phase === "first draw") init.resolve();
      await setImmediate();
      const committed = phase === "first draw" ? 2 : 0;
      assert.equal(view.revision(), committed);
      view.window.dispatchEvent(new Event("pagehide"));
      assert.equal(await Promise.race([proof, setImmediate("pending")]), "rejected");
      init.resolve();
      await setImmediate();
      assert.equal(view.revision(), committed);
    });
  }

  test("closing a loading iframe cancels the pending draw before removing it", async () => {
    const page = await open();
    const pending = new Map();
    const view = await trialView(undefined, {animation:{
      request(fn) { pending.set(0, fn); return 0; },
      cancel(id) { pending.delete(id); },
    }});
    let removed;
    const app = await installedApp(page, "granted", undefined, frame => {
      frame.paintTrial = (_module, _epoch, _batches, _revision, session, signal) => view.paint(session, signal);
      frame.remove = () => {
        removed ??= [pending.size, getEventListeners(view.window, "pagehide").length,
          getEventListeners(view.window, "runepanic").length];
      };
      queueMicrotask(frame.onload);
    });
    app.review.launch(app.item);
    await setImmediate();
    const draw = view.window.__cavettoWebHostOnFrame;
    draw(1n, 2n, true);
    assert.equal(pending.size, 1);
    app.close();
    assert.deepEqual(removed, [0, 0, 0]);
    assert.notEqual(view.window.__cavettoWebHostOnFrame, draw);
    draw(2n, 2n, true);
    assert.equal(pending.size, 0);
    await setImmediate();
    assert.equal(app.released(), 1);
    assert.equal(page.count("stop-vm"), 1);
    page.fire("pagehide");
  });

  test("retiring the iframe detaches only its own input callback", async () => {
    for (const replaced of [false, true]) {
      const view = await trialView();
      const session = new AbortController();
      const proof = view.paint({signal:session.signal, stop:() => session.abort()});
      await setImmediate();
      view.window.__cavettoWebHostOnFrame(1n, 2n, true);
      assert.equal(await proof, 1);
      const receive = view.window.__cavettoWebHostOnEvents;
      const next = () => {};
      if (replaced) view.window.__cavettoWebHostOnEvents = next;
      view.window.dispatchEvent(new Event("runepanic"));
      assert.equal(session.signal.aborted, true);
      if (replaced) assert.equal(view.window.__cavettoWebHostOnEvents, next);
      else {
        assert.notEqual(view.window.__cavettoWebHostOnEvents, receive);
        let freed = 0;
        view.window.__cavettoWebHostOnEvents("", {free() { freed++; }});
        assert.equal(freed, 1);
      }
    }
  });

  test("a detached installed view cannot dispatch its queued input before pagehide", async () => {
    const view = await trialView();
    const session = new AbortController();
    let dispatched = 0, freed = 0;
    const proof = view.paint({signal:session.signal, stop:() => session.abort(),
      dispatch() { dispatched++; }});
    await setImmediate();
    view.window.__cavettoWebHostOnFrame(1n, 2n, true);
    await proof;
    view.window.__cavettoWebHostOnEvents("", {
      resolve:() => '[{"scene_revision":2}]', free:() => { freed++; },
    });
    view.frameElement.isConnected = false;
    await setImmediate();
    assert.equal(session.signal.aborted, true);
    assert.equal(dispatched, 0);
    assert.equal(freed, 1);
  });

  test("leaving an installed app iframe stops queued inputs and retires a late reply", async () => {
    const view = await trialView();
    const session = new AbortController();
    const turn = Promise.withResolvers();
    let dispatched = 0;
    const proof = view.paint({signal:session.signal, stop:() => session.abort(),
      dispatch() { dispatched++; return turn.promise; }});
    await setImmediate();
    view.window.__cavettoWebHostOnFrame(1n, 2n, true);
    assert.equal(await proof, 1);
    const freed = [];
    for (const id of [1, 2]) {
      view.window.__cavettoWebHostOnEvents("", {
        resolve:() => '[{"scene_revision":2}]', free:() => freed.push(id),
      });
    }
    await setImmediate();
    assert.equal(dispatched, 1);
    view.window.dispatchEvent(new Event("pagehide"));
    assert.equal(session.signal.aborted, true);
    assert.deepEqual(freed, [1, 2]);
    turn.resolve({revision:3, batches:[[]]});
    await setImmediate();
    assert.equal(view.revision(), 2);
    assert.equal(dispatched, 1);
    assert.deepEqual(freed, [1, 2]);
  });

  for (const fault of ["init", "missing proof", "invalid revision"]) {
    test("startup retires the coordinator on " + fault, async () => {
      const page = await open("compile");
      const proto = page.Coordinator.prototype;
      const close = proto.closeWorkspace;
      const draining = Promise.withResolvers();
      let retired = 0;
      proto.closeWorkspace = function() {
        retired++;
        return close.call(this).then(() => draining.promise);
      };
      proto.postMessage = function() {
        if (fault === "init") throw Error("send failed");
        const proof = fault === "missing proof" ? undefined : {instances:8, revision:"4"};
        this.onmessage({data:{type:"ready", proof}});
      };
      page.resume();
      await setImmediate();
      assert.equal(retired, 1);
      assert.equal(page.timers.size, 0);
      assert.equal(page.count("release"), 0);
      assert.equal(page.get("#retry").hidden, false);
      page.fire("pagehide");
      draining.resolve();
      await setImmediate();
      assert.equal(retired, 1);
      assert.equal(page.count("release"), 1);
    });
  }

  test("a synchronous input send failure frees its handle and waits for close", async () => {
    const page = await open("close");
    page.frame();
    await setImmediate();
    page.Coordinator.prototype.postMessage = () => { throw Error("send failed"); };
    page.click();
    page.fire("pagehide");
    await setImmediate();
    assert.equal(page.count("free"), 1);
    assert.equal(page.count("close"), 1);
    assert.equal(page.count("release"), 0);
    page.finish();
    await setImmediate();
    assert.equal(page.count("release"), 1);
  });

  for (const failure of ["shell", "welcome"]) {
    test("startup " + failure + " failure aborts and drains the other response body before release", async () => {
      const sibling = Promise.withResolvers();
      let pending;
      let integrity;
      const page = await open(undefined, performance, {
        resource(path, options) {
          const shell = path === "/apps/shell.js.json";
          if (shell) integrity = options.integrity;
          const read = () => {
            if (failure === (shell ? "shell" : "welcome")) {
              if (shell) return {manifest:'{"artifact_id":"wrong:release"}', source:""};
              throw new Error("Welcome unavailable");
            }
            pending = options.signal;
            return sibling.promise;
          };
          return {ok:true, json:read, text:read};
        },
      });
      assert.equal(integrity, "integrity");
      assert.equal(pending.aborted, true);
      assert.equal(page.get("#retry").hidden, false);
      assert.equal(page.count("commit"), 0);
      assert.equal(page.count("release"), 0);
      sibling.reject(pending.reason);
      await setImmediate();
      assert.equal(page.count("release"), 1);
      assert.equal(page.count("prepare"), 0);
    });
  }

  test("runtime bundle retirement waits for the body as well as workspace close", async () => {
    const body = Promise.withResolvers();
    let loading = false;
    let signal;
    const page = await open("close", performance, {
      resource(path, options) {
        if (loading) return {ok:true, json() {
          signal = options.signal;
          return body.promise;
        }};
      },
    });
    page.frame();
    await setImmediate();
    await assert.rejects(page.resources.bundle("unknown.js"), /Unknown application/);
    loading = true;
    const reading = assert.rejects(page.resources.bundle("shell.js"), {name:"AbortError"});
    await setImmediate();
    page.fire("pagehide");
    await setImmediate();
    assert.equal(signal.aborted, true);
    assert.equal(page.count("close"), 1);
    page.finish();
    await setImmediate();
    assert.equal(page.count("release"), 0);
    body.reject(signal.reason);
    await reading;
    await setImmediate();
    assert.equal(page.count("release"), 1);
  });

  test("engine failure retires the pending Rune download before the workspace lock is released", async () => {
    const page = await open("engine-error");
    assert.deepEqual(page.calls, ["cancel-download", "release"]);
    assert.equal(page.get("#retry").hidden, false);
    page.timeout();
    await setImmediate();
    assert.equal(page.count("init"), 0);
    assert.equal(page.count("cancel-download"), 1);
  });

  test("the last departing engine caller cancels the transfer and a late failure cannot evict its retry", async () => {
    const requests = [];
    const first = Promise.withResolvers();
    const page = await open(undefined, performance, {engine(signal) {
      requests.push(signal);
      if (requests.length === 1) return first.promise;
    }});
    const controller = new AbortController();
    const waiter = page.engine(controller.signal);
    page.timeout();
    await setImmediate();
    assert.equal(page.count("release"), 1);
    assert.equal(requests[0]?.aborted, false);
    controller.abort();
    await assert.rejects(waiter, {name:"AbortError"});
    assert.equal(requests[0].aborted, true);
    await assert.rejects(page.engine(controller.signal), {name:"AbortError"});
    assert.equal(requests.length, 1);

    const retry = page.engine();
    assert.equal(await retry, page.module);
    first.reject(Error("Previous fetch failed"));
    await setImmediate();
    assert.equal(page.engine(), retry);
    assert.equal(requests.length, 2);
    const late = new AbortController();
    const cached = page.engine(late.signal);
    late.abort();
    await assert.rejects(cached, {name:"AbortError"});
    assert.equal(page.engine(), retry);
    page.fire("pagehide");
  });

  for (const reason of ["timeout", "pagehide"]) {
    test(`a stalled SpiderMonkey download releases the site on ${reason} and remains shared`, async () => {
      const page = await open("engine");
      assert.equal(page.count("compile"), 1);
      const cached = page.engine();
      if (reason === "timeout") page.timeout();
      else page.fire(reason);
      await setImmediate();
      assert.equal(page.count("release"), 1);
      assert.equal(page.get("#retry").hidden, reason === "pagehide");
      page.resume();
      await setImmediate();
      assert.equal(page.count("engine"), 1);
      assert.equal(page.count("init"), 0);
      assert.equal(page.engine(), cached);
      assert.equal(await cached, page.module);
    });
  }

  test("panic retires scheduled and late provider wakes before polling", async () => {
    const page = await open();
    page.frame();
    await setImmediate();
    page.wake();
    await setImmediate();
    assert.equal(page.count("poll"), 1);
    const read = assert.rejects(page.readFeed(), {name:"AbortError"});
    page.wake();
    page.fire("runepanic");
    page.wake();
    await setImmediate();
    page.wake();
    await setImmediate();
    assert.equal(page.count("poll"), 1);
    assert.equal(page.count("cancel-feed"), 1);
    await read;
    assert.equal(page.count("close"), 1);
    assert.equal(page.count("release"), 0);
    page.fire("pagehide");
    await setImmediate();
    assert.deepEqual(page.calls.slice(-2), ["close", "release"]);
  });

  for (const reason of ["pagehide", "runepanic"]) {
    test(reason + " retires pending site parsers and the package verifier before releasing ownership", async () => {
      const page = await open("parsers");
      const {resources} = page;
      assert.equal(resources.canSelectOpml, true);
      const {verify} = resources.packageReview();
      const caller = new AbortController();
      const operations = () => Promise.allSettled([
        resources.previewOpml("xml", {}, caller.signal),
        resources.exportOpml({}, "notes.opml", caller.signal),
        resources.parseLocalEpub("book.epub", Uint8Array.of(1)),
        verify(new Uint8Array(65), new Uint8Array(32)),
      ]);
      const pending = operations();
      const names = ["preview-opml", "export-opml", "epub", "verify"];
      await setImmediate();
      for (const name of names) assert.equal(page.count("begin-" + name), 1);
      page.fire(reason);
      await setImmediate();
      for (const name of names) {
        const retired = "cancel-" + name;
        assert.equal(page.count(retired), 1, name);
        assert.ok(page.calls.indexOf(retired) < page.calls.indexOf("release"));
      }
      assert.equal(page.count("close"), 1);
      assert.equal(page.count("release"), 1);
      assert.equal(page.timers.size, 0);
      assert.equal(caller.signal.aborted, false);
      const later = operations();
      await setImmediate();
      for (const name of names) assert.equal(page.count("begin-" + name), 1);
      for (const results of [await pending, await later]) {
        assert.ok(results.every(item => item.status === "rejected"));
        assert.equal(results[2].reason.code, "PARSER_UNAVAILABLE");
      }
    });
  }

  test("a missing EPUB export stays unavailable and the verifier still has its own timeout", async () => {
    const page = await open();
    assert.equal(page.resources.parseLocalEpub, undefined);
    page.frame();
    await setImmediate();
    const {verify} = page.resources.packageReview();
    const failure = assert.rejects(verify(new Uint8Array(65), new Uint8Array(32)), /Could not verify/);
    await setImmediate();
    assert.equal(page.timers.size, 1);
    const [expire] = page.timers;
    expire();
    await failure;
    assert.equal(page.count("cancel-verify"), 1);
    assert.equal(page.timers.size, 0);
    page.fire("pagehide");
    await setImmediate();
    assert.equal(page.count("cancel-verify"), 1);
    assert.equal(page.count("release"), 1);
  });

  test("cancelling one parser leaves independent site operations live", async () => {
    const page = await open("parsers");
    const {resources} = page;
    const caller = new AbortController();
    const cancelled = assert.rejects(resources.previewOpml("xml", {}, caller.signal), {name:"AbortError"});
    const read = resources.parseLocalEpub("book.epub", Uint8Array.of(1));
    const {verify} = resources.packageReview();
    const verified = verify(new Uint8Array(65), new Uint8Array(32));
    caller.abort();
    await cancelled;
    assert.equal(page.count("cancel-preview-opml"), 1);
    assert.equal(page.count("cancel-epub"), 0);
    assert.equal(page.count("cancel-verify"), 0);
    page.reply("epub", {title:"Book"});
    page.reply("verify", {id:"org.example.notes"});
    assert.deepEqual(await read, {title:"Book"});
    assert.deepEqual(await verified, {id:"org.example.notes"});
    page.fire("pagehide");
    await setImmediate();
    assert.equal(page.count("cancel-epub"), 1);
    assert.equal(page.count("cancel-verify"), 1);
    assert.equal(page.count("release"), 1);
    assert.equal(page.timers.size, 0);
  });
}
