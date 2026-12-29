import assert from "node:assert/strict";
import test from "node:test";
import {setImmediate} from "node:timers/promises";
import {open} from "./web-application.mjs";

export function siteWorkerTests() {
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
