import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import test from "node:test";
import {setImmediate} from "node:timers/promises";
import vm from "node:vm";
import {open} from "./web-application.mjs";
import {workerWasm} from "./web-worker-fixture.mjs";

// Drive the real Worker and WASI stream imports. Only the command's I/O
// sequence is scripted. Leave input waiting even for a malformed turn.
async function workerRecords({startup = {}, repeat = false, interrupt = "", reply = Buffer.from("\n")} = {}) {
  const mailbox = new SharedArrayBuffer(Math.max(8, reply.length + 4));
  const size = new Int32Array(mailbox, 0, 1);
  const module = new WebAssembly.Module(workerWasm());
  const memory = new WebAssembly.Memory({initial:3});
  const vector = new DataView(memory.buffer);
  const self = {addEventListener(type, callback) { this["on" + type] = callback; }};
  let frames, steps, reads;
  function start(wasi) {
    for (const step of steps) {
      const read = step === null;
      const bytes = read ? new Uint8Array(Math.max(16, reply.length)) : Buffer.from(step.stderr ?? step);
      vector.setUint32(0, 32, true);
      vector.setUint32(4, bytes.length, true);
      new Uint8Array(memory.buffer, 32).set(bytes);
      if (read) {
        wasi.fd_read(0, 0, 1, 8);
        reads.push(Buffer.from(memory.buffer, 32, vector.getUint32(8, true)).toString());
      } else wasi.fd_write(step.stderr ? 2 : 1, 0, 1, 8);
    }
  }
  const context = vm.createContext({self, AbortController, TextDecoder, TextEncoder, SharedArrayBuffer,
    Atomics:{load:Atomics.load, store:Atomics.store, wait() { throw Error("Unexpected wait"); }},
    WebAssembly:{Module:WebAssembly.Module, instantiate:async (_, {wasi_snapshot_preview1:wasi}) =>
      ({exports:{memory, _start:() => start(wasi)}})},
    postMessage(data) {
      frames.push(data);
      if (!data.error) {
        new Uint8Array(mailbox, 4).set(reply);
        Atomics.store(size, 0, reply.length);
      }
    },
  });
  const load = async name => new vm.SourceTextModule(
    await readFile(new URL("../../platforms/web/" + name, import.meta.url), "utf8"), {context});
  return async (...script) => {
    const worker = await load("cavetto-spidermonkey-worker.js");
    await worker.link(load);
    await worker.evaluate();
    steps = script;
    frames = [];
    reads = [];
    Atomics.store(size, 0, 1);
    const data = {mailbox, module, boot:{}, ...startup};
    if (interrupt === "messageerror") self.onmessageerror();
    const opening = self.onmessage({data});
    if (interrupt === "duplicate") self.onmessage({data});
    await opening;
    if (repeat) await self.onmessage({data});
    return {frames:structuredClone(frames), pending:Atomics.load(size, 0), reads,
      cleared:!new Uint8Array(mailbox, 4).some(Boolean)};
  };
}

async function preview() {
  let now = 100;
  const page = await open(undefined, {now:() => now});
  page.fire("pagehide");
  const host = new page.Coordinator(() => {});
  const output = [];
  host.onmessage = ({data}) => output.push(data);
  host.postMessage({type:"init", candidate:{}});
  await setImmediate();
  assert.deepEqual(output.map(frame => frame.type), ["emit", "ready"]);
  output.length = 0;
  const worker = page.vmWorker();
  const size = new Int32Array(worker.mailbox, 0, 1);
  return {page, host, worker, size, output, at(value) { now = value; }};
}

export function coordinatorTests() {
  test("WASI rejects a malformed or second startup before reading a boot record", async () => {
    const error = {error:"Invalid SpiderMonkey Worker startup message"};
    for (const startup of [{boot:null}, {boot:[]}, {mailbox:new ArrayBuffer(8)},
      {mailbox:new SharedArrayBuffer(4)}, {module:null}]) {
      const run = await workerRecords({startup});
      const {frames, reads} = await run(null);
      assert.deepEqual(frames, [error]);
      assert.deepEqual(reads, []);
    }
    for (const interrupt of ["messageerror", "duplicate"]) {
      const run = await workerRecords({interrupt});
      const {frames, reads} = await run(null);
      assert.deepEqual(frames, [error]);
      assert.deepEqual(reads, []);
    }
    const run = await workerRecords({repeat:true});
    const {frames, reads} = await run(null);
    assert.deepEqual(reads, ["{}\n"]);
    assert.deepEqual(frames, [{error:"SpiderMonkey Worker exited unexpectedly"}, error]);
  });

  test("WASI consumes only a single complete mailbox record", async () => {
    for (const line of ["{}", "{}\n{}", "{}\n{}\n"]) {
      const run = await workerRecords({reply:new TextEncoder().encode(line)});
      const {frames, reads, pending, cleared} = await run(null, '{"batches":[]}\n', null);
      assert.deepEqual(reads, ["{}\n"]);
      assert.equal(frames.at(-1).error, "Invalid SpiderMonkey Worker response");
      assert.equal(pending, 0);
      assert.ok(cleared);
    }
  });

  test("WASI capability reply byte limit includes the newline and does not limit events", async () => {
    const ask = '{"capability":{"id":"storage.app"}}\n';
    const scene = '{"batches":[]}\n';
    for (const [request, length, allowed] of [[ask, 131072, true], [ask, 131073, false], [scene, 131073, true]]) {
      const record = value => JSON.stringify({capabilityReply:{value}}) + "\n";
      const reply = Buffer.from(record("雪" + "x".repeat(length - Buffer.byteLength(record("雪")))));
      const run = await workerRecords({reply});
      const {frames, reads, pending, cleared} = await run(null, request, null);
      assert.equal(reads.length, allowed ? 2 : 1);
      if (allowed) assert.equal(reads[1], reply.toString());
      else assert.equal(frames.at(-1).error, "Invalid SpiderMonkey Worker response");
      assert.equal(pending, 0);
      assert.ok(cleared);
    }
  });

  test("a cancelled opening cannot return a provider after its reply settled", async () => {
    const page = await open("provider-boot");
    const startup = new AbortController();
    const cancelled = assert.rejects(page.openProvider(undefined, {signal:startup.signal}), {name:"AbortError"});
    await setImmediate();
    page.vmWorker().onmessage({data:{batches:[], revision:1}});
    startup.abort();
    await cancelled;
    assert.equal(page.count("stop-vm"), 1);
    page.fire("pagehide");
  });

  test("an oversized capability reply never enters the event mailbox", async () => {
    const page = await open();
    const provider = await page.openProvider({
      manifest:JSON.stringify({artifact_id:"shell:release"}),
      installedStorage:async () => ({value:"x".repeat(128 << 10)}),
    });
    const worker = page.vmWorker();
    const size = new Int32Array(worker.mailbox, 0, 1);
    const rejected = assert.rejects(provider.dispatch([]), /Invalid SpiderMonkey Worker response/);
    assert.ok(Atomics.exchange(size, 0, 0) > 0);
    await worker.onmessage({data:{capability:{id:"storage.app"}}});
    await rejected;
    assert.equal(Atomics.load(size, 0), 0);
    assert.equal(page.count("stop-vm"), 1);
    page.fire("pagehide");
  });

  test("WASI joins fragmented responses and withholds a complete record with a trailing fragment", async () => {
    const run = await workerRecords();
    const parts = Array.from({length:128}, (_, i) => String(i).padStart(1024, "x"));
    const prefix = '{"batches":[],"reply":"';
    const {frames} = await run(null, prefix, ...parts, '"}', "\n", null);
    assert.deepEqual(frames, [{batches:[], reply:parts.join("")}, {error:"SpiderMonkey Worker exited unexpectedly"}]);

    for (const tail of [['"}\n{'], ['"}', "\n", "{"], ['"}\n{}\n'], ['"}\n', "{}\n"]]) {
      const turn = await run(null, prefix, "draft", ...tail, null);
      assert.equal(turn.pending, 1);
      assert.deepEqual(turn.frames, [{error:"Unexpected extra SpiderMonkey startup response"}]);
    }
  });

  test("WASI rejects invalid records before publishing a capability or taking input", async () => {
    const run = await workerRecords();
    const ask = '{"capability":{"id":"storage.app"}}\n';
    const read = null;
    for (const steps of [
      [ask, read, read], [[0xe9], read, ask, read], [read, "\ufeff", ask, read],
      [read, '{"capability":{"id":"', [0xff], '"}}\n', read],
      [read, '{"capability":{},"batches":[]}\n', read],
      [read, '{"capability":{},"error":"failure"}\n', read], [read, '{"capability":[]}\n', read],
      [read, 'private-document\n', read], [read, 'null\n', read],
    ]) {
      const {frames, pending} = await run(...steps);
      assert.equal(pending, 1);
      assert.equal(frames.length, 1);
      assert.match(frames[0].error, /Invalid SpiderMonkey Worker response|not valid for encoding/);
    }
    const {frames} = await run(read, ask, read, '{"batches":[],"reply":"', [0xe9, 0x9b], [0xaa],
      '"}\n', read, '{"batches":[],"dev_error":"failed"}\n', read);
    assert.deepEqual(frames, [{capability:{id:"storage.app"}}, {batches:[], reply:"雪"},
      {batches:[], dev_error:"failed"}, {error:"SpiderMonkey Worker exited unexpectedly"}]);
    const diagnostic = await run(read, {stderr:"earlier "}, {stderr:"failure"}, "private-document\n", read);
    assert.deepEqual(diagnostic.frames, [{error:"earlier failure"}]);
  });

  test("a failed init rejects queued input without resolving it or blocking a clean retry", async () => {
    const page = await open();
    page.fire("pagehide");
    const host = new page.Coordinator(() => {}, null, {open:async () => ({feed:true})});
    const output = [];
    host.onmessage = ({data}) => output.push(data);
    host.onerror = error => output.push({error:error.message});
    let resolved = 0;
    const input = {type:"dispatch_events", id:1, resolveInput() {
      resolved++;
      return [{scene_revision:4}];
    }};
    host.postMessage({type:"init", expiresAt:0});
    host.postMessage(input);
    await setImmediate();
    assert.match(output[0].error, /expired/);
    assert.equal(output[1].ok, false);
    assert.match(output[1].error, /not initialized/);
    assert.equal(resolved, 0);
    host.postMessage({type:"init"});
    host.postMessage({...input, id:2});
    await setImmediate();
    assert.equal(resolved, 1);
    assert.equal(output.at(-1).ok, true);
    await host.closeWorkspace();
  });

  test("input expires before first delivery, but a submitted action keeps its own execution budget", async () => {
    const {page, host, worker, output, at, size} = await preview();
    const events = [{scene_revision:4}];
    host.postMessage({type:"dispatch_events", id:1, expiresAt:125, resolveInput() {
      at(125);
      return events;
    }});
    host.postMessage({type:"dispatch_events", id:2, events, expiresAt:150, dispatchUntilMs:Date.now() - 1});
    await setImmediate();
    assert.equal(Atomics.load(size, 0), 0);
    assert.deepEqual(output.map(frame => [frame.id, frame.ok]), [[1,false],[2,false]]);
    assert.equal(page.count("stop-vm"), 0);
    host.postMessage({type:"dispatch_events", id:3, events, expiresAt:150});
    await setImmediate();
    assert.ok(Atomics.exchange(size, 0, 0) > 0);
    assert.equal(page.lastDelay(), 5000);
    at(151);
    await worker.onmessage({data:{batches:[[]], revision:5}});
    await setImmediate();
    assert.deepEqual(output.slice(2).map(frame => frame.type), ["emit","cmd_result"]);
    assert.equal(output.at(-1).data.proof.revision, 5);
  });

  test("a wake during preparation polls only after the workspace is installed", async () => {
    const page = await open("prepare");
    page.wake();
    page.wake();
    assert.equal(page.count("poll"), 0);
    page.resume();
    await setImmediate();
    assert.equal(page.count("poll"), 1);
    page.fire("pagehide");
  });

  for (const response of ["batch", "capability"]) {
    test("a pending capability cannot overlap a second " + response, async () => {
      const {page, host, worker, output, size} = await preview();
      host.postMessage({type:"dispatch_events", id:1, events:[{scene_revision:4}]});
      await setImmediate();
      assert.ok(Atomics.exchange(size, 0, 0) > 0);
      const receive = worker.onmessage;
      const request = {capability:{id:"unused"}};
      const pending = receive({data:request});
      await receive({data:response === "batch" ? {batches:[[]], revision:5} : request});
      await pending;
      await setImmediate();
      assert.equal(Atomics.load(size, 0), 0);
      assert.deepEqual(output.map(frame => [frame.type,frame.ok]), [["cmd_result",false]]);
      assert.equal(output[0].error, "Invalid SpiderMonkey Worker response");
      assert.equal(page.count("stop-vm"), 1);
      assert.equal(host.mailboxUsage.reservedBytes, 0);
    });

    test("a late input " + response + " cannot beat a delayed VM timeout", async () => {
      const {page, host, worker, output, at, size} = await preview();
      host.postMessage({type:"dispatch_events", id:1, events:[{scene_revision:4}]});
      await setImmediate();
      assert.ok(Atomics.exchange(size, 0, 0) > 0);
      const receive = worker.onmessage;
      const pending = response === "capability" && receive({data:{capability:{id:"unused"}}});
      at(5100);
      if (pending) await pending;
      else await receive({data:{batches:[[]], revision:5}});
      await setImmediate();
      assert.equal(Atomics.load(size, 0), 0);
      assert.deepEqual(output.map(frame => [frame.type,frame.ok]), [["cmd_result",false]]);
      assert.match(output[0].error, /deadline/);
      assert.equal(page.count("stop-vm"), 1);
      assert.equal(host.mailboxUsage.reservedBytes, 0);
      host.postMessage({type:"hot_reload", id:2, candidate:{}});
      await setImmediate();
      assert.equal(output.at(-1).ok, true);
    });
  }

  test("same-revision input queued behind a reload stays with its originating scene", async () => {
    const {page, host, output, worker} = await preview();
    let resolutions = 0;
    const events = [{scene_revision:4}];
    host.postMessage({type:"hot_reload", id:1, candidate:{}});
    host.postMessage({type:"dispatch_events", id:2, resolveInput() { resolutions++; return events; }});
    host.postMessage({type:"dispatch_events", id:3, events});
    await setImmediate();
    const replacement = page.vmWorker();
    assert.notEqual(replacement, worker);
    assert.equal(resolutions, 0);
    const results = output.filter(frame => frame.type === "cmd_result");
    assert.deepEqual(results.map(frame => [frame.id,frame.ok]), [[1,true],[2,false],[3,false]]);
    assert.ok(results.slice(1).every(frame => /Stale input/.test(frame.error)));
    const size = new Int32Array(replacement.mailbox, 0, 1);
    assert.equal(Atomics.load(size, 0), 0);
    host.postMessage({type:"dispatch_events", id:4, events});
    await setImmediate();
    assert.ok(Atomics.exchange(size, 0, 0) > 0);
    await replacement.onmessage({data:{batches:[], revision:4}});
    await setImmediate();
    assert.equal(output.at(-1).id, 4);
    assert.equal(output.at(-1).ok, true);
  });

  test("queued development and storage commands never follow a replacement VM", async () => {
    const {page, host, output} = await preview();
    const commands = ["edit_provider", "dispatch_store_action", "install_host_override", "remove_host_override",
      "eval_source", "apply_hmr_module", "storage_cleanup", "storage_usage", "read_providers"];
    host.postMessage({type:"hot_reload", id:"reload", candidate:{}});
    for (const type of commands) host.postMessage({type, id:type});
    await setImmediate();
    const worker = page.vmWorker();
    const size = new Int32Array(worker.mailbox, 0, 1);
    assert.equal(Atomics.load(size, 0), 0);
    const replies = output.filter(frame => frame.type === "cmd_result");
    assert.deepEqual(replies.map(frame => [frame.id, frame.ok]),
      [["reload", true], ...commands.map(id => [id, false])]);
    assert.ok(replies.slice(1).every(frame => /Stale Worker generation/.test(frame.error)));
    host.postMessage({type:"edit_provider", id:"current"});
    await setImmediate();
    assert.ok(Atomics.exchange(size, 0, 0) > 0);
    await worker.onmessage({data:{batches:[], revision:4, reply:"{}"}});
    await setImmediate();
    assert.deepEqual([output.at(-1).id, output.at(-1).ok], ["current", true]);
  });

  test("failed reload keeps queued commands bound to the original VM", async () => {
    const {host, worker, size, output} = await preview();
    host.postMessage({type:"hot_reload", id:1, expiresAt:0, candidate:{}});
    host.postMessage({type:"read_providers", id:2});
    await setImmediate();
    assert.ok(Atomics.exchange(size, 0, 0) > 0);
    await worker.onmessage({data:{batches:[], revision:4, reply:"{}"}});
    await setImmediate();
    assert.deepEqual(output.map(frame => [frame.id, frame.ok]), [[1, false], [2, true]]);
  });

  test("a reload that expires behind input skips the live workspace checkpoint", async () => {
    let now = 100;
    const page = await open("action", {now:() => now});
    page.fire("pagehide");
    const host = new page.Coordinator(() => {});
    const output = [];
    host.onmessage = ({data}) => output.push(data);
    host.postMessage({type:"init", candidate:{feed:true}});
    const input = {type:"dispatch_events", events:[{scene_revision:4}]};
    host.postMessage({...input, id:1});
    await setImmediate();
    assert.equal(page.count("action"), 1);
    const reload = {type:"hot_reload", candidate:{}, expiresAt:33100};
    host.postMessage({...reload, id:2, prepareUntilMs:Date.now() + 1000});
    host.postMessage({...input, id:3});
    now = 1100;
    page.resume();
    await setImmediate();
    const replies = output.filter(frame => frame.type === "cmd_result");
    assert.deepEqual(replies.map(frame => [frame.id, frame.ok]), [[1,true], [2,false], [3,true]]);
    assert.match(replies[1].error, /preparation expired in the Worker queue/);
    assert.equal(page.count("saving"), 0);
    assert.equal(page.count("checkpoint"), 0);
    assert.equal(page.count("action"), 2);
    assert.ok(!output.some(frame => frame.type === "reset_scene"));
    host.postMessage({...reload, id:4, prepareUntilMs:Date.now() + 1000});
    await setImmediate();
    assert.equal(page.count("checkpoint"), 1);
    assert.equal(output.at(-1).ok, true);
    assert.equal(output.at(-1).id, 4);
  });

  test("a reload expiring during Worker construction never sends boot or replaces the live VM", async () => {
    let now = 100;
    let expire = false;
    const page = await open(undefined, {now:() => now}, {
      createWorker() { if (expire) now = 125; },
    });
    page.fire("pagehide");
    const host = new page.Coordinator(() => {});
    const output = [];
    host.onmessage = ({data}) => output.push(data);
    host.postMessage({type:"init", candidate:{}});
    await setImmediate();
    const worker = page.vmWorker();
    const bytes = host.mailboxUsage.reservedBytes;
    output.length = 0;
    expire = true;
    host.postMessage({type:"hot_reload", candidate:{}, id:1, expiresAt:125});
    await setImmediate();
    assert.deepEqual(output.map(frame => [frame.id,frame.ok]), [[1,false]]);
    assert.match(output[0].error, /expired|timed out|deadline/);
    assert.equal(page.vmWorker(), worker);
    assert.equal(host.mailboxUsage.reservedBytes, bytes);
    host.postMessage({type:"dispatch_events", id:2, events:[{scene_revision:4}]});
    await setImmediate();
    await worker.onmessage({data:{batches:[], revision:4}});
    await setImmediate();
    assert.equal(output.at(-1).ok, true);
  });

  test("a delayed action and an independent poll both publish while queued input expires", async () => {
    let now = 100;
    const page = await open("action", {now:() => now});
    page.frame();
    await setImmediate();
    const initial = page.count("commit");
    page.click();
    await setImmediate();
    page.click();
    page.wake();
    now = 10100;
    page.resume();
    await setImmediate();
    assert.equal(page.count("resolve"), 1);
    assert.equal(page.count("action"), 1);
    assert.equal(page.count("poll"), 1);
    assert.equal(page.count("commit"), initial + 2);
    assert.equal(page.count("free"), 2);
    page.fire("pagehide");
  });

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

  for (const fault of ["frame", "commit"]) {
    test(`a failed ${fault} retires the workspace and its pending input only once`, async () => {
      const page = await open("close");
      page.frame();
      await setImmediate();
      assert.ok(page.get("#startup").hidden);
      page.failOn(fault);
      page.click();
      if (fault === "frame") page.frame();
      await setImmediate();
      assert.equal(page.count("free"), 1);
      assert.equal(page.count("close"), 1);
      assert.equal(page.get("#retry").hidden, false);
      assert.equal(page.count("release"), 0);
      const attempts = page.count(fault);
      page.fire("runepanic");
      page.frame();
      page.click();
      await setImmediate();
      assert.equal(page.count(fault), attempts);
      assert.equal(page.count("free"), 2);
      page.finish();
      page.fire("pagehide");
      await setImmediate();
      assert.equal(page.count("close"), 1);
      assert.equal(page.count("release"), 1);
    });
  }

  test("failure on the first media frame retires the workspace without waiting for timeout", async () => {
    const page = await open();
    page.failOn("frame");
    page.frame();
    await setImmediate();
    assert.equal(page.get("#retry").hidden, false);
    assert.equal(page.count("release"), 1);
    assert.equal(page.count("close"), 1);
    assert.equal(page.timers.size, 0);
  });

  for (const phase of ["compile", "init"]) {
    test(`a late Rune ${phase} cannot start an expired workspace`, async () => {
      const page = await open(phase);
      assert.equal(page.count(phase), 1);
      page.timeout();
      await setImmediate();
      assert.equal(page.get("#retry").hidden, false, "offer recovery before the bindings return");
      assert.equal(page.count("release"), 0);
      page.resume();
      await setImmediate();
      assert.equal(page.count("init"), phase === "init" ? 1 : 0);
      assert.equal(page.count("start"), 0);
      assert.equal(page.count("commit"), 0);
      assert.equal(page.count("release"), 1);
      assert.equal(page.get("#retry").hidden, false);
    });
  }

  for (const fault of ["wrong-start", "wrong-memory"]) {
    test(`a compilable engine with ${fault} is rejected before startup and evicted for retry`, async () => {
      const page = await open(fault);
      assert.equal(page.count("start"), 0);
      assert.equal(page.get("#retry").hidden, false);
      assert.equal(page.count("engine"), 1);
      const retry = page.engine();
      assert.equal(retry, page.engine());
      assert.equal(await retry, page.module);
      assert.equal(page.count("engine"), 2);
      assert.equal(retry, page.engine());
      page.fire("pagehide");
    });
  }

  test("a reload stops waiting for compilation without cancelling the shared engine", async () => {
    const page = await open("engine");
    const cached = page.engine();
    const coordinator = new page.Coordinator(() => {});
    const results = [];
    coordinator.onmessage = ({data}) => results.push(data);
    coordinator.postMessage({type:"hot_reload", id:1, candidate:{}, prepareUntilMs:Date.now() + 10000});
    coordinator.postMessage({type:"read_providers", id:2});
    await setImmediate();
    assert.equal(results.length, 0);
    page.expirePreparation();
    await setImmediate();
    assert.deepEqual(results.map(({id, ok}) => [id, ok]), [[1, false], [2, false]]);
    assert.match(results[0].error, /expired|deadline/);
    assert.match(results[1].error, /Unsupported/);
    assert.equal(coordinator.mailboxUsage.peakBytes, 0);
    page.resume();
    await setImmediate();
    assert.equal(page.engine(), cached);
    assert.equal(await cached, page.module);
    assert.equal(page.count("engine"), 1);
    assert.equal(results.length, 2);
    page.fire("pagehide");
  });

  test("Deck cannot treat a terminal or malformed Worker response as a layout rejection", async () => {
    const page = await open();
    const bundle = {manifest:JSON.stringify({artifact_id:"shell-deck:release"})};
    const terminal = "SpiderMonkey Worker exited unexpectedly";
    const invalid = "Invalid SpiderMonkey Worker response";
    for (const [data, message] of [
      [{error:terminal}, terminal],
      [{error:"WASI exit 1"}, "WASI exit 1"],
      [{error:"diagnostic", batches:[]}, invalid],
      [{error:"diagnostic", dev_error:"failed"}, invalid],
      [{dev_error:"invalid optional layout", batches:[]}, invalid],
      [{dev_error:"failed", capability:{id:"storage.app"}}, invalid],
    ]) {
      const provider = await page.openProvider(bundle);
      const failed = assert.rejects(provider.dispatch({message:{type:"state", value:{}}}),
        error => error === provider.signal.reason && error.message === message &&
          error.code !== "APPLICATION_TURN_FAILED");
      await page.vmWorker().onmessage({data});
      await failed;
      assert.equal(provider.signal.aborted, true);
    }
    const idle = await page.openProvider(bundle);
    page.vmWorker().onmessage({data:{error:terminal}});
    assert.equal(idle.signal.reason.message, terminal);
    assert.notEqual(idle.signal.reason.code, "APPLICATION_TURN_FAILED");
    const oversized = await page.openProvider(bundle);
    await assert.rejects(oversized.dispatch({message:{type:"state", value:"a".repeat(1 << 20)}}),
      error => error.code !== "APPLICATION_TURN_FAILED" && /Input batch too large/.test(error.message));
    assert.equal(oversized.signal.aborted, true);
    page.fire("pagehide");
  });

  test("closing a provider retires the pending turn and its timer immediately", async () => {
    const page = await open();
    const worker = await page.openProvider();
    const count = page.timers.size;
    const reason = Error("workspace retired");
    let failed;
    const turn = worker.send({input:true}).catch(error => { failed = error; });
    assert.equal(page.timers.size, count + 1);
    worker.close(reason);
    worker.close();
    await setImmediate();
    assert.equal(failed, reason);
    assert.equal(page.timers.size, count);
    await turn;
    page.fire("pagehide");
  });

  for (const fault of ["messageerror", "unsolicited reply", "malformed terminal error"]) {
    test("an idle Worker retires on " + fault + " before accepting another input", async () => {
      const {page, host, worker, output, size} = await preview();
      if (fault === "messageerror") worker.dispatchEvent(new Event("messageerror"));
      else if (fault === "malformed terminal error") worker.onmessage({data:{error:{toString:0}}});
      else worker.onmessage({data:{batches:[[]], revision:5}});
      assert.equal(page.count("stop-vm"), 1);
      assert.equal(host.mailboxUsage.reservedBytes, 0);
      assert.deepEqual(output, []);
      host.postMessage({type:"dispatch_events", id:1, events:[{scene_revision:4}]});
      await setImmediate();
      assert.equal(Atomics.load(size, 0), 0);
      assert.deepEqual(output.map(d => [d.id, d.ok]), [[1,false]]);
      host.postMessage({type:"hot_reload", id:2, candidate:{}});
      await setImmediate();
      assert.equal(output.at(-1).ok, true);
      assert.ok(host.mailboxUsage.reservedBytes > 0);
      assert.equal(page.count("stop-vm"), 1);
    });
  }

  test("malformed Worker errors settle the turn and release the mailbox for reload", async () => {
    for (const field of [
      {dev_error:{toString:0}}, {error:{toString:0}}, {error:""}, {dev_error:false},
      {dev_error:"failed", reply:"success"}, {dev_error:"failed", batches:[0]},
      {dev_error:"failed", capability:{id:"storage.app"}},
    ]) {
      const {page, host, worker, output} = await preview();
      host.postMessage({type:"eval_source", id:1});
      await setImmediate();
      await worker.onmessage({data:{batches:[], ...field}});
      await setImmediate();
      assert.deepEqual(output.map(d => [d.id, d.ok]), [[1,false]]);
      assert.match(output[0].error, /Invalid SpiderMonkey Worker response/);
      assert.equal(page.count("stop-vm"), 1);
      assert.equal(host.mailboxUsage.reservedBytes, 0);
      host.postMessage({type:"hot_reload", id:2, candidate:{}});
      await setImmediate();
      assert.equal(output.at(-1).ok, true);
      assert.ok(host.mailboxUsage.reservedBytes > 0);
    }
  });

  test("an empty development exception fails the command but an empty result still succeeds", async () => {
    const run = await workerRecords();
    const {frames:[, failure, success]} = await run(null, '{"revision":4,"batches":[]}\n', null,
      '{"revision":4,"batches":[],"dev_error":""}\n', null, '{"revision":4,"batches":[],"reply":""}\n', null);
    const {page, host, worker, output} = await preview();
    for (const [id, type] of ["eval_source", "apply_hmr_module", "eval_source"].entries()) {
      host.postMessage({type, id, source:id === 2 ? '""' : 'throw ""'});
      await setImmediate();
      await worker.onmessage({data:id === 2 ? success : failure});
      await setImmediate();
    }
    assert.deepEqual(output.map(d => [d.id, d.ok]), [[0,false],[1,false],[2,true]]);
    assert.ok(output[0].error && output[1].error);
    assert.equal(output[2].data.raw, "");
    assert.equal(page.count("stop-vm"), 0);
  });

  test("development calls spend their original budget in the queue and still accept timely replies", async () => {
    const {page, host, worker, output, at} = await preview();
    host.postMessage({type:"eval_source", id:1});
    host.postMessage({type:"read_providers", id:2, expiresAt:115});
    host.postMessage({type:"install_host_override", id:3, expiresAt:125});
    await setImmediate();
    assert.equal(page.lastDelay(), 10000);
    at(115);
    await worker.onmessage({data:{dev_error:"script failed"}});
    await setImmediate();
    assert.deepEqual(output.map(d => [d.id, d.ok]), [[1,false],[2,false]]);
    assert.match(output[1].error, /expired in the queue/);
    assert.equal(page.lastDelay(), 10);
    at(124);
    await worker.onmessage({data:{batches:[[]], revision:5, reply:'{"value":1}'}});
    await setImmediate();
    assert.deepEqual(output.slice(2).map(d => d.type), ["emit","cmd_result"]);
    assert.equal(output[3].data.value, 1);
    assert.equal(page.count("stop-vm"), 0);
    worker.onmessage({data:{error:"Incomplete SpiderMonkey response before input"}});
    assert.equal(page.count("stop-vm"), 1);
    assert.equal(host.mailboxUsage.reservedBytes, 0);
    assert.equal(output.length, 4);
  });

  for (const type of ["read_providers", "apply_hmr_module"]) {
    test(`a late ${type} reply cannot publish a scene before its delayed timer runs`, async () => {
      const {page, host, worker, output, at} = await preview();
      host.postMessage({type, id:1, expiresAt:125});
      await setImmediate();
      const receive = worker.onmessage;
      at(125);
      await receive({data:{batches:[[]], revision:5, reply:"{}"}});
      await setImmediate();
      assert.deepEqual(output.map(d => [d.type, d.ok]), [["cmd_result",false]]);
      assert.match(output[0].error, /deadline/);
      assert.equal(host.mailboxUsage.reservedBytes, 0);
      assert.equal(page.count("stop-vm"), 1);
      host.postMessage({type:"hot_reload", id:2, candidate:{}});
      await setImmediate();
      assert.equal(output.at(-1).ok, true);
      await receive({data:{get capability() { assert.fail("retired Worker inspected a reply"); }}});
      assert.equal(page.count("stop-vm"), 1);
    });
  }

  test("a capability reply cannot outlive a failed or expired development turn", async () => {
    const {page, host, worker, output, size, at} = await preview();
    const request = {data:{capability:{id:"unavailable"}}};
    host.postMessage({type:"edit_provider", id:1});
    await setImmediate();
    assert.equal(page.lastDelay(), 8000);
    assert.ok(Atomics.exchange(size, 0, 0) > 0);
    const receive = worker.onmessage;
    const late = receive(request);
    await receive({data:{dev_error:"script failed"}});
    await late;
    assert.equal(Atomics.load(size, 0), 0);
    host.postMessage({type:"eval_source", id:2, expiresAt:125});
    await setImmediate();
    assert.ok(Atomics.exchange(size, 0, 0) > 0);
    await receive({data:{get capability() { assert.fail("previous turn handled a request"); }}});
    await worker.onmessage(request);
    assert.ok(Atomics.exchange(size, 0, 0) > 0, "a timely capability reply wakes stdin");
    const pending = worker.onmessage(request);
    at(125);
    await pending;
    await setImmediate();
    assert.equal(Atomics.load(size, 0), 0);
    assert.deepEqual(output.map(d => [d.id, d.ok]), [[1,false],[2,false]]);
    assert.match(output[1].error, /deadline/);
    assert.equal(host.mailboxUsage.reservedBytes, 0);
  });

  for (const workspace of [false, true]) {
    test(`an expired init closes the ${workspace ? "workspace" : "VM"} before publishing a ready frame`, async () => {
      let now = 100;
      const page = await open(undefined, {now:() => now});
      const resources = workspace ? {open:async () => ({feed:true})} : undefined;
      const host = new page.Coordinator(() => { now += workspace ? 30000 : 25; }, null, resources);
      const output = [], errors = [];
      host.onmessage = ({data}) => output.push(data.type);
      host.onerror = error => errors.push(error.message);
      host.postMessage({type:"init", candidate:{}, expiresAt:workspace ? undefined : 125});
      await setImmediate();
      assert.deepEqual(output, []);
      assert.equal(errors.length, 1);
      assert.match(errors[0], /deadline|timed out|expired/);
      if (workspace) assert.equal(page.count("close"), 1);
      else assert.ok(host.mailboxUsage.peakBytes > 0);
      assert.equal(host.mailboxUsage.reservedBytes, 0);
      if (workspace) await host.closeWorkspace();
      assert.equal(page.count("close"), workspace ? 1 : 0);
      page.fire("pagehide");
    });
  }

  test("a shorter command deadline also bounds validation before committing a reload", async () => {
    let now = 100;
    const page = await open(undefined, {now:() => now});
    const host = new page.Coordinator(() => { now = 125; });
    const output = [];
    host.onmessage = ({data}) => output.push(data);
    host.postMessage({type:"hot_reload", id:4, candidate:{}, expiresAt:125});
    await setImmediate();
    assert.deepEqual(output.map(d => [d.type, d.id, d.ok]), [["cmd_result", 4, false]]);
    assert.match(output[0].error, /timed out|expired/);
    assert.ok(host.mailboxUsage.peakBytes > 0);
    assert.equal(host.mailboxUsage.reservedBytes, 0);
    page.fire("pagehide");
  });

  for (const phase of ["poll", "action", "recovery"]) {
    test(`retiring a coordinator drains an in-flight ${phase} without publishing its result`, async () => {
      const page = await open(phase);
      const coordinator = new page.Coordinator(() => {}, null, {open:async () => ({feed:true})});
      const output = [];
      coordinator.onmessage = ({data}) => output.push(data.type);
      coordinator.onerror = () => output.push("error");
      coordinator.postMessage({type:"init"});
      await setImmediate();
      assert.deepEqual(output, ["emit", "ready"]);
      if (phase === "poll") page.wake();
      else coordinator.postMessage({type:"dispatch_events", events:[{scene_revision:4}], id:3});
      await setImmediate();
      assert.equal(page.count(phase), 1);
      const draining = coordinator.closeWorkspace();
      assert.equal(draining, coordinator.closeWorkspace());
      page.resume();
      await draining;
      assert.deepEqual(output, ["emit", "ready"]);
      assert.equal(page.count("close"), 1);
      page.fire("pagehide");
    });
  }
}
