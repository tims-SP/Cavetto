import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import test from "node:test";
import {setImmediate} from "node:timers/promises";
import vm from "node:vm";
import {open} from "./web-application.mjs";

// Exercise the disposable iframe's callbacks with generated Rune bindings
// represented by one drawable scene. The parent stays open throughout.
async function trialView(initializing) {
  const window = new EventTarget();
  const frameElement = {getBoundingClientRect:() => ({left:0, top:0})};
  const context = vm.createContext({
    window, frameElement, innerWidth:64, innerHeight:64, requestAnimationFrame:queueMicrotask,
    addEventListener:window.addEventListener.bind(window), removeEventListener:window.removeEventListener.bind(window),
    document:{body:{style:{}}, visibilityState:"visible", querySelector:() => ({})},
    parent:{document:{elementFromPoint:() => frameElement}},
  });
  let revision = 0;
  const bindings = {
    default:() => initializing, cavetto_web_start() {}, cavetto_web_validate_batches() {},
    cavetto_web_commit_batch:() => JSON.stringify({ok:true, nodeCount:1, sceneRevision:++revision}),
    cavetto_web_snapshot:tree => JSON.stringify({
      frameSeq:tree ? 1 : 0, generation:42, sceneRevision:revision,
      sceneSnapshot:{type:"text", text:"visible"}, gcp:{root:{bounds:{x:1, y:1, width:8, height:8}}},
    }),
  };
  const url = new URL("../../platforms/web/site/trial-view.js", import.meta.url);
  const view = new vm.SourceTextModule(await readFile(url, "utf8"), {context});
  await view.link(() => new vm.SyntheticModule(Object.keys(bindings), function() {
    for (const [key, value] of Object.entries(bindings)) this.setExport(key, value);
  }, {context}));
  await view.evaluate();
  return {window, paint:session => frameElement.paintTrial(null, 42, [[], []], 2, session),
    revision:() => revision};
}

export function siteWorkerTests() {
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
