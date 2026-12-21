// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-events-add-abort-listener-"));
const probe = join(dir,"events-add-abort-listener.cjs");
const script = String.raw`{
  const {addAbortListener,getEventListeners} = process.getBuiltinModule("events");
  const report = value => {
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  const failure = e => e == null ? null : [e.name ?? String(e), e.code ?? null, e.message ?? String(e)];
  (async()=>{
    const state = {};
    {
      const controller = new AbortController();
      const {signal} = controller;
      const invalid = [
        () => addAbortListener(),
        () => addAbortListener(undefined, () => {}),
        () => addAbortListener(null, () => {}),
        () => addAbortListener({}, () => {}),
        () => addAbortListener(signal),
        () => addAbortListener(signal, {}),
        () => addAbortListener(signal, undefined),
      ];
      state.invalid = [];
      for (const call of invalid) {
        try { call(); state.invalid.push("returned"); }
        catch (e) { state.invalid.push(failure(e)); }
      }
      state.invalidAfter = getEventListeners(signal, "abort").length;
    }
    {
      const controller = new AbortController();
      const {signal} = controller;
      let called = false;
      const disposable = addAbortListener(signal, () => { called = true; });
      state.disposableType = typeof disposable;
      state.disposeType = typeof disposable[Symbol.dispose];
      state.protoIsNull = Object.getPrototypeOf(disposable) === null;
      state.keys = Object.keys(disposable).length;
      state.symbols = Object.getOwnPropertySymbols(disposable).length;
      state.calledBefore = called;
      state.listenersBefore = getEventListeners(signal, "abort").length;
      controller.abort();
      state.calledAfter = called;
      state.listenersAfter = getEventListeners(signal, "abort").length;
      disposable[Symbol.dispose]();
      state.listenersAfterSecondDispose = getEventListeners(signal, "abort").length;
    }
    {
      const signal = AbortSignal.abort();
      let called = false;
      let argType = null;
      let argTarget = null;
      const disposable = addAbortListener(signal, e => {
        called = true;
        argType = typeof e;
        argTarget = e && e.target === signal;
      });
      state.alreadyAbortedSync = called;
      state.alreadyAbortedListeners = getEventListeners(signal, "abort").length;
      await Promise.resolve();
      state.alreadyAbortedMicrotask = called;
      state.alreadyAbortedArgType = argType;
      state.alreadyAbortedArgTarget = argTarget;
      state.alreadyAbortedDisposeType = typeof disposable[Symbol.dispose];
      disposable[Symbol.dispose]();
      state.alreadyAbortedAfterDispose = getEventListeners(signal, "abort").length;
    }
    {
      const controller = new AbortController();
      const {signal} = controller;
      let thisValue = null;
      let eventType = null;
      let eventTarget = null;
      const listener = function (e) {
        thisValue = this;
        eventType = typeof e === "object" && e !== null ? e.type : typeof e;
        eventTarget = e && e.target === signal;
      };
      addAbortListener(signal, listener);
      const before = getEventListeners(signal, "abort").length;
      controller.abort();
      state.normalBefore = before;
      state.normalThisIsUndefined = thisValue === undefined;
      state.normalThisIsSignal = thisValue === signal;
      state.normalThisType = typeof thisValue;
      state.normalEventType = eventType;
      state.normalEventTarget = eventTarget;
      state.normalAfter = getEventListeners(signal, "abort").length;
    }
    {
      const controller = new AbortController();
      const {signal} = controller;
      let called = false;
      const disposable = addAbortListener(signal, () => { called = true; });
      state.disposeBefore = getEventListeners(signal, "abort").length;
      disposable[Symbol.dispose]();
      state.disposeAfter = getEventListeners(signal, "abort").length;
      controller.abort();
      state.disposeCalled = called;
      state.disposeAfterAbort = getEventListeners(signal, "abort").length;
      disposable[Symbol.dispose]();
      state.disposeIdempotent = getEventListeners(signal, "abort").length;
    }
    {
      const controller = new AbortController();
      const {signal} = controller;
      const order = [];
      signal.addEventListener("abort", e => {
        order.push("stop");
        e.stopImmediatePropagation();
      });
      signal.addEventListener("abort", () => order.push("skipped"));
      let targetOk = null;
      addAbortListener(signal, e => {
        order.push("added");
        targetOk = e && e.target === signal;
      });
      state.stopBefore = getEventListeners(signal, "abort").length;
      controller.abort();
      state.stopOrder = order;
      state.stopTargetOk = targetOk;
      state.stopAfter = getEventListeners(signal, "abort").length;
    }
    {
      const controller = new AbortController();
      const {signal} = controller;
      const order = [];
      signal.addEventListener("abort", () => order.push("first"));
      addAbortListener(signal, () => order.push("added"));
      signal.addEventListener("abort", () => order.push("last"));
      controller.abort();
      state.interleavedOrder = order;
    }
    await Promise.resolve();
    {
      const controller = new AbortController();
      const {signal} = controller;
      const order = [];
      let disposed = false;
      const disposable = addAbortListener(signal, () => order.push("abort"));
      controller.abort();
      Promise.resolve().then(() => order.push("microtask"));
      if (!disposed) { disposable[Symbol.dispose](); disposed = true; }
      await Promise.resolve();
      state.microtaskOrder = order;
    }
    state.dup = (() => {
      const c = new AbortController();
      const seen = [];
      const fn = e => seen.push(["fn", e.target === c.signal]);
      const h1 = addAbortListener(c.signal, fn);
      const h2 = addAbortListener(c.signal, fn);
      const original = getEventListeners(c.signal,"abort")[0] === fn;
      const beforeDispose = getEventListeners(c.signal, "abort").length;
      h1[Symbol.dispose]();
      const afterDispose = getEventListeners(c.signal, "abort").length;
      c.abort();
      h2[Symbol.dispose]();
      return {original,beforeDispose, afterDispose, seen, after: getEventListeners(c.signal, "abort").length};
    })();
    state.abortedDisposeEarly = (() => {
      const signal = AbortSignal.abort();
      const seen = [];
      const h = addAbortListener(signal, () => seen.push("fired"));
      const during = getEventListeners(signal, "abort").length;
      h[Symbol.dispose]();
      return {sync: seen.slice(), seen, during, after: getEventListeners(signal, "abort").length};
    })();
    state.interleavedResistant = (() => {
      const c = new AbortController();
      const seen = [];
      c.signal.addEventListener("abort", () => seen.push("regular"));
      addAbortListener(c.signal, () => seen.push("resistantA"));
      c.signal.addEventListener("abort", e => { e.stopImmediatePropagation(); seen.push("stop"); });
      addAbortListener(c.signal, () => seen.push("resistantB"));
      c.signal.addEventListener("abort", () => seen.push("never"));
      c.abort();
      return {seen, after: getEventListeners(c.signal, "abort").length};
    })();
    state.identity = (() => {
      const c = new AbortController();
      const seen = [];
      let receiver = null;
      const fn = function (e) { receiver = this; seen.push(e.target === c.signal); };
      addAbortListener(c.signal, fn);
      addAbortListener(c.signal, () => seen.push("other"));
      c.abort();
      return {receiverIsUndefined: receiver === undefined, receiverIsSignal: receiver === c.signal, receiverType: typeof receiver, seen};
    })();
    state.handlerDisposes = (() => {
      const c = new AbortController();
      const seen = [];
      let second = null;
      addAbortListener(c.signal, () => { seen.push("first"); second[Symbol.dispose](); });
      second = addAbortListener(c.signal, () => seen.push("second"));
      c.abort();
      const afterFirst = getEventListeners(c.signal, "abort").length;
      second[Symbol.dispose]();
      return {seen, afterFirst, after: getEventListeners(c.signal, "abort").length};
    })();
    state.abortTwice = (() => {
      const c = new AbortController();
      const seen = [];
      addAbortListener(c.signal, () => seen.push("a"));
      c.abort();
      const afterFirst = getEventListeners(c.signal, "abort").length;
      c.abort();
      return {seen, afterFirst, afterSecond: getEventListeners(c.signal, "abort").length};
    })();
    await Promise.resolve();
    { const c=new AbortController(), seen=[];
      let first;
      c.signal.onabort=e=>{first=e;seen.push("blocked");e.stopImmediatePropagation();};
      addAbortListener(c.signal,e=>seen.push([e===first,e.target===c.signal]));
      c.abort();state.propertyStop=seen;
    }
    report({status:"PASS",state});
  })().catch(e=>report({status:"FAIL",error:String(e),stack:e.stack}));
}`;
type Packet = {
  status:string;
  state:{
    invalid:([string,string,string]|string)[];
    invalidAfter:number;
    disposableType:string;
    disposeType:string;
    protoIsNull:boolean;
    calledBefore:boolean;
    calledAfter:boolean;
    listenersBefore:number;
    listenersAfter:number;
    alreadyAbortedSync:boolean;
    alreadyAbortedMicrotask:boolean;
    normalBefore:number;
    normalThisIsUndefined:boolean; normalThisIsSignal:boolean;
    normalEventType:string;
    normalEventTarget:boolean;
    normalAfter:number;
    disposeBefore:number;
    disposeAfter:number;
    disposeCalled:boolean;
    stopOrder:string[];
    stopBefore:number;
    stopAfter:number;
    stopTargetOk:boolean;
    interleavedOrder:string[];
    microtaskOrder:string[];
  };
};
function run(cmd:string,args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:9000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && line, r.error?.message ?? (r.stdout + r.stderr).slice(0,1200));
  const packet = JSON.parse(JSON.parse(line).payload) as Packet;
  assert.equal(packet.status, "PASS", line.slice(0,600));
  return packet;
}
try {
  writeFileSync(probe, script);
  const ref = run(process.execPath, [probe]);
  for (const entry of ref.state.invalid) {
    assert.notEqual(entry, "returned");
    assert.equal(entry[0], "TypeError");
    assert.equal(entry[1], "ERR_INVALID_ARG_TYPE");
  }
  assert.equal(ref.state.invalidAfter, 0);
  assert.equal(ref.state.disposableType, "object");
  assert.equal(ref.state.disposeType, "function");
  assert.equal(ref.state.calledBefore, false);
  assert.equal(ref.state.calledAfter, true);
  assert.equal(ref.state.listenersBefore, 1);
  assert.equal(ref.state.listenersAfter, 0);
  assert.equal(ref.state.alreadyAbortedSync, false);
  assert.equal(ref.state.alreadyAbortedMicrotask, true);
  assert.equal(ref.state.normalThisIsUndefined, false);
  assert.equal(ref.state.normalEventType, "abort");
  assert.equal(ref.state.normalEventTarget, true);
  assert.equal(ref.state.normalBefore, 1);
  assert.equal(ref.state.normalAfter, 0);
  assert.equal(ref.state.disposeBefore, 1);
  assert.equal(ref.state.disposeAfter, 0);
  assert.equal(ref.state.disposeCalled, false);
  assert.deepEqual(ref.state.stopOrder, ["stop", "added"]);
  assert.equal(ref.state.stopTargetOk, true);
  assert.deepEqual(ref.state.interleavedOrder, ["first", "added", "last"]);
  assert.deepEqual(ref.state.microtaskOrder, ["abort", "microtask"]);
  const actual = run(resolve(executable), [join(import.meta.dirname,"dist/bootstrap.js"), probe, join(dir,"app")]);
  assert.deepEqual(actual, ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref.state ?? {}).length}));
} finally { rmSync(dir, {recursive:true, force:true}); }
