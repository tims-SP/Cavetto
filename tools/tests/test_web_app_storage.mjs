// Host lease tests. Real browser I/O is covered separately.
import { test } from "node:test";
import assert from "node:assert/strict";
import { appStorage } from "../../platforms/web/site/app-storage.js";

const id = "org.example.notes";
const publisher = "1".repeat(64);
const installation = "fcc9f0d4-0cae-4d80-aeda-e43ff01db8be";
const approved = {id, publisher, capabilities:["storage.app"]};
const release = (version, slot, epoch, storage = "granted") =>
  ({version, slot, epoch, storage, digest:String(version).repeat(64)});
const abandoned = release(3, "b", 22);
const first = release(1, "a", 11);
const updated = release(3, "b", 33);

function workspace() {
  const business = new Map();
  let record;
  const store = {
    async read() { return structuredClone(record); },
    async writeBusiness(app, key, slot, data) {
      assert.equal(app, id);
      assert.equal(key, installation);
      business.set(slot, structuredClone(data));
    },
    async readBusiness(app, key, slot) {
      assert.equal(app, id);
      assert.equal(key, installation);
      return structuredClone(business.get(slot));
    },
  };
  function select(active, candidate = null, highest = candidate ?? active) {
    record = {schema:1, publisher, id, installation, highest:highest.version, digest:highest.digest,
      state:candidate ? "activating" : "stable", active, candidate};
  }
  function start(controller = new AbortController(), caps = approved.capabilities) {
    const {version, digest} = record.candidate ?? record.active;
    return appStorage(store, structuredClone(record), {...approved, capabilities:caps, version, digest}, controller.signal);
  }
  return {select, start, store, business, get record() { return record; }};
}

const worker = new AbortController();
const call = (lease, action, args, signal = worker.signal) =>
  lease.invoke({id:"storage.app", action, args}, signal);
const get = (lease, key = "note") => call(lease, "get", {key});
const set = (lease, value, key = "note") => call(lease, "set", {key, value});
const denied = {status:"denied"};

async function seed(host) {
  host.select(null, {...first, token:"one"});
  const trial = await host.start();
  assert.deepEqual(await get(trial), {key:"note", value:null});
  assert.deepEqual(await set(trial, "A"), {key:"note", ok:true});
  assert.equal(host.business.size, 0);
  await trial.stage();
  host.select(first);
  assert.deepEqual(await set(trial, "obsolete"), denied);
}

test("interrupted trial cannot publish B over A, committed data survives reopening", async () => {
  const host = workspace();
  await seed(host);
  host.select(first, {...abandoned, token:"two"});
  const candidate = await host.start();
  assert.equal((await get(candidate)).value, "A");
  assert.equal((await set(candidate, "B")).ok, true);
  assert.equal((await get(candidate)).value, "B");
  candidate.close();
  await assert.rejects(candidate.stage());
  assert.equal(host.business.has("b"), false);
  host.select(first, null, abandoned);
  const stable = await host.start();
  assert.equal((await get(stable)).value, "A");
  assert.equal((await set(stable, "C")).ok, true);
  stable.close();
  assert.equal((await get(await host.start())).value, "C");
  host.select(first, {...updated, token:"three"});
  const retry = await host.start();
  assert.equal((await get(retry)).value, "C");
  await set(retry, "D");
  await retry.stage();
  assert.equal(host.business.get("a").values.note, "C");
  host.select(updated);
  assert.equal((await get(await host.start())).value, "D");
});

test("denial and absent declaration preserve but never reveal retained storage", async () => {
  const host = workspace();
  await seed(host);
  const undeclared = await host.start(new AbortController(), []);
  assert.deepEqual(await get(undeclared), denied);
  const no = {...updated, storage:"denied"};
  host.select(first, {...no, token:"two"});
  const trial = await host.start();
  assert.deepEqual(await get(trial), denied);
  assert.deepEqual(await set(trial, "B"), denied);
  await trial.stage();
  host.select(no);
  assert.deepEqual(await get(await host.start()), denied);
  assert.equal(host.business.get("b").values.note, "A");
});

test("a changed candidate copy cannot replace confirmed private data", async () => {
  const host = workspace();
  await seed(host);
  host.select(first, {...updated, token:"two"});
  const trial = await host.start();
  await set(trial, "B");
  const write = host.store.writeBusiness;
  host.store.writeBusiness = async (...args) => {
    await write(...args);
    host.business.get(updated.slot).values.note = "altered";
  };
  await assert.rejects(trial.stage(), /copy changed/);
  assert.equal(host.business.get(first.slot).values.note, "A");
});

test("staging checks the new epoch against the private byte limit before writing", async () => {
  const host = workspace();
  const old = {...first, epoch:9};
  const next = {...updated, epoch:10, token:"trial"};
  host.select(old, next);
  const chunk = "x".repeat(65480);
  const values = Object.fromEntries(Array.from({length:512}, (_, i) => [i, chunk]));
  values.note = "";
  const saved = {id, publisher, installation, digest:old.digest, epoch:old.epoch, values};
  const limit = 32 << 20;
  values.note = "x".repeat(limit - Buffer.byteLength(JSON.stringify(saved)));
  let written;
  host.store.readBusiness = async (_id, _installation, slot) => slot === next.slot ? written : saved;
  host.store.writeBusiness = async (_id, _installation, slot, data) => {
    assert.equal(slot, next.slot);
    written = data;
  };
  const over = await host.start();
  await assert.rejects(over.stage(), /storage limit/);
  assert.equal(written, undefined);
  assert.equal(saved.epoch, old.epoch);

  values.note = values.note.slice(1);
  const exact = await host.start();
  await exact.stage();
  assert.equal(written.epoch, next.epoch);
  assert.equal(Buffer.byteLength(JSON.stringify(written)), limit);
});

test("replaced identity, revoked permission, retired worker or stale token cannot act", async () => {
  for (const change of [r => { r.publisher = "2".repeat(64); }, r => { r.enabled = false; },
    r => { r.installation = crypto.randomUUID(); }, r => { r.candidate.token = "changed"; },
    r => { r.candidate.storage = "denied"; }, r => { r.candidate.epoch++; },
    r => { r.candidate.slot = "a"; }, r => { r.active.digest = "9".repeat(64); }]) {
    const host = workspace();
    await seed(host);
    host.select(first, {...updated, token:"two"});
    const trial = await host.start();
    assert.deepEqual(await call(trial, "get", {key:"note"}, AbortSignal.abort()), denied);
    change(host.record);
    assert.deepEqual(await get(trial), denied);
    assert.deepEqual(await set(trial, "B"), denied);
    await assert.rejects(trial.stage());
    assert.equal(host.business.size, 1);
  }
});

test("invalid operations, byte limits, special keys and corrupt snapshots", async () => {
  const host = workspace();
  await seed(host);
  const stable = await host.start();
  assert.deepEqual(await stable.invoke({id:"clipboard", action:"get", args:{key:"note"}}, worker.signal), denied);
  assert.deepEqual(await call(stable, "set", {key:"note"}), denied);
  assert.deepEqual(await get(stable, "界".repeat(86)), denied);
  assert.deepEqual(await set(stable, "a".repeat(65536)), denied);
  assert.deepEqual(await set(stable, {safe:true}, "__proto__"), {ok:true, key:"__proto__"});
  assert.deepEqual(await get(await host.start(), "__proto__"), {key:"__proto__", value:{safe:true}});
  assert.equal({}.safe, undefined);
  host.business.get("a").epoch++;
  await assert.rejects(host.start());
  host.business.clear();
  await assert.rejects(host.start());
});

test("storage captures the validated key and nested value before checking the lease", async () => {
  const host = workspace();
  await seed(host);
  const stable = await host.start();
  const args = {key:"note", value:{title:"before"}};
  const writing = call(stable, "set", args);
  args.key = "other";
  args.value.title = "x".repeat(65536);
  assert.deepEqual(await writing, {key:"note", ok:true});
  const reopened = await host.start();
  const query = {key:"note"};
  const reading = call(reopened, "get", query);
  query.key = "other";
  assert.deepEqual(await reading, {key:"note", value:{title:"before"}});
  assert.equal((await get(reopened, "other")).value, null);
});

test("storage limits count the serialized UTF-8 bytes and leave the lease usable on failure", async () => {
  const host = workspace();
  await seed(host);
  const stable = await host.start();
  const key = "界".repeat(84) + "😀"; // 256 bytes
  assert.deepEqual(await set(stable, "", key + "a"), denied);
  assert.deepEqual(await set(stable, "", ""), denied);
  assert.deepEqual(await set(stable, 1n, key), {status:"error"});
  assert.deepEqual(await set(stable, "", key), {key, ok:true});
  for (const tail of ["a", "é", "界", "😀", "\ud800", "\n"]) {
    const size = Buffer.byteLength(JSON.stringify({key, value:tail}));
    const exact = "x".repeat(65536 - size) + tail;
    assert.deepEqual(await set(stable, exact, key), {key, ok:true});
    assert.deepEqual(await set(stable, exact + "x", key), denied);
    assert.equal((await get(stable, key)).value, exact);
  }
  assert.equal((await get(await host.start(), key)).value, (await get(stable, key)).value);
});

test("a stable commit survives a lost reply and the next write on the same lease", async t => {
  for (const interruption of ["retired caller", "selection read failed"]) {
    await t.test(interruption, async () => {
      const host = workspace();
      await seed(host);
      const lease = await host.start();
      const caller = new AbortController();
      const save = host.store.writeBusiness;
      const read = host.store.read;
      host.store.writeBusiness = async (...args) => {
        await save(...args);
        host.store.writeBusiness = save;
        if (interruption === "retired caller") caller.abort();
        else host.store.read = async () => {
          host.store.read = read;
          throw Error("selection not readable");
        };
      };
      const reply = await call(lease, "set", {key:"note", value:"B"}, caller.signal);
      assert.deepEqual(reply, interruption === "retired caller" ? denied : {status:"error"});
      assert.equal(host.business.get("a").values.note, "B");
      assert.deepEqual(await get(lease), {key:"note", value:"B"});
      assert.deepEqual(await set(lease, "C", "other"), {key:"other", ok:true});
      await lease.close();
      const reopened = await host.start();
      assert.deepEqual(await get(reopened), {key:"note", value:"B"});
      assert.deepEqual(await get(reopened, "other"), {key:"other", value:"C"});
    });
  }
});

test("trial writes remain private until the final selection check succeeds", async () => {
  const host = workspace();
  await seed(host);
  host.select(first, {...updated, token:"new"});
  const trial = await host.start();
  const read = host.store.read;
  let calls = 0;
  host.store.read = async () => {
    if (++calls === 2) throw Error("selection not readable");
    return read();
  };
  assert.deepEqual(await set(trial, "rejected"), {status:"error"});
  assert.deepEqual(await get(trial), {key:"note", value:"A"});
  await trial.stage();
  assert.equal(host.business.get("b").values.note, "A");
});

test("a failed publication never acknowledges a stable write or replaces A", async () => {
  const host = workspace();
  await seed(host);
  host.store.writeBusiness = async () => { throw Error("quota"); };
  const stable = await host.start();
  assert.deepEqual(await set(stable, "B"), {status:"error"});
  assert.equal((await get(stable)).value, "A");
  host.select(first, {...abandoned, token:"two"});
  const trial = await host.start();
  await set(trial, "B");
  await assert.rejects(trial.stage());
  assert.equal(host.business.get("a").values.note, "A");
});

test("retirement after the host read cancels the pending reply and a not-yet-started write", async t => {
  for (const operation of ["get", "set"]) {
    for (const stop of ["close", "abort"]) {
      await t.test(operation + " then " + stop, async () => {
        const host = workspace();
        await seed(host);
        const controller = new AbortController();
        const stable = await host.start(controller);
        const reply = operation === "get" ? get(stable) : set(stable, "late");
        // The store has returned its snapshot. The caller hasn't resumed yet.
        await Promise.resolve();
        if (stop === "close") await stable.close();
        else controller.abort();
        assert.deepEqual(await reply, denied);
        assert.equal(host.business.get("a").values.note, "A");
        assert.deepEqual(await get(await host.start()), {key:"note", value:"A"});
      });
    }
  }
});

test("close waits for an already started publication and retires its reply", async () => {
  const host = workspace();
  await seed(host);
  const stable = await host.start();
  const started = Promise.withResolvers();
  const finish = Promise.withResolvers();
  const write = host.store.writeBusiness;
  host.store.writeBusiness = async (...args) => {
    started.resolve();
    await finish.promise;
    return write(...args);
  };
  const reply = set(stable, "B");
  await started.promise;
  let closed = false;
  const draining = stable.close().then(() => { closed = true; });
  assert.deepEqual(await get(stable), denied);
  assert.equal(closed, false);
  assert.equal(host.business.get("a").values.note, "A");
  finish.resolve();
  assert.deepEqual(await reply, denied);
  await draining;
  assert.equal(closed, true);
  assert.deepEqual(await get(await host.start()), {key:"note", value:"B"});
});

test("late read, overlapping write and retired reply cannot commit over the next lease", async () => {
  const host = workspace();
  await seed(host);
  host.select(first, {...updated, token:"two"});
  const trial = await host.start();
  const normalRead = host.store.read;
  let resume;
  host.store.read = () => new Promise(resolve => { resume = () => resolve(normalRead()); });
  const pending = set(trial, "B");
  assert.deepEqual(await set(trial, "second"), denied);
  const draining = trial.close();
  resume();
  assert.deepEqual(await pending, denied);
  await draining;
  host.store.read = normalRead;
  await assert.rejects(trial.stage());
  assert.equal(host.business.size, 1);
  assert.equal(host.business.get("a").values.note, "A");
});
