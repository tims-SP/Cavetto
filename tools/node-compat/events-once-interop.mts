// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-events-once-"));
const probe = join(dir,"events-once.cjs");
const script = String.raw`{
  const {once,getEventListeners,EventEmitter} = process.getBuiltinModule("events");
  const report = value => {
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  const failure = e => e == null ? null : [e.name ?? String(e), e.code ?? null];
  (async()=>{
    const state = {};
    {
      state.onceCalls = [];
      class Tracked extends EventEmitter {
        once(name, listener) {
          state.onceCalls.push(name);
          return super.once(name, listener);
        }
      }
      const emitter = new Tracked();
      const pending = once(emitter, "ready");
      state.wrapped = ["ready", "error"].map(name =>
        emitter.rawListeners(name)[0].listener === emitter.listeners(name)[0]);
      state.beforeArgs = getEventListeners(emitter, "ready").length;
      state.errorBeforeArgs = getEventListeners(emitter, "error").length;
      emitter.emit("ready", 1, "two", {three:3});
      const args = await pending;
      state.args = args.map(a => a && typeof a === "object" ? Object.keys(a).join(",") : a);
      state.afterArgs = getEventListeners(emitter, "ready").length;
      state.errorAfterArgs = getEventListeners(emitter, "error").length;
    }
    {
      const emitter = new EventEmitter();
      const pending = once(emitter, "ready");
      emitter.emit("error", new Error("boom"));
      try {
        await pending;
        state.errorResult = "resolved";
      } catch (e) {
        state.errorResult = [e.name, e.message, e.code ?? null];
      }
      state.afterErrorReady = getEventListeners(emitter, "ready").length;
      state.afterErrorError = getEventListeners(emitter, "error").length;
    }
    {
      const emitter = new EventEmitter();
      const controller = new AbortController();
      const pending = once(emitter, "ready", {signal:controller.signal});
      state.abortBeforeReady = getEventListeners(emitter, "ready").length;
      state.abortBeforeSignal = getEventListeners(controller.signal, "abort").length;
      controller.abort();
      try {
        await pending;
        state.abortResult = "resolved";
      } catch (e) {
        state.abortResult = [e.name, e.code ?? null];
      }
      state.abortAfterReady = getEventListeners(emitter, "ready").length;
      state.abortAfterSignal = getEventListeners(controller.signal, "abort").length;
    }
    {
      const emitter = new EventEmitter();
      const controller = new AbortController();
      controller.abort("pre");
      try {
        await once(emitter, "ready", {signal:controller.signal});
        state.preAborted = "resolved";
      } catch (e) {
        state.preAborted = [e.name, e.code ?? null];
      }
      state.preAbortedReady = getEventListeners(emitter, "ready").length;
    }
    {
      const emitter = new EventEmitter();
      const invalid = [
        () => once({}, "ready"),
        () => once(5, "ready"),
        () => once(emitter, "ready", {signal:null}),
        () => once(emitter, "ready", {signal:5}),
        () => once(emitter, "ready", {signal:{}}),
        () => once(emitter, "ready", null),
      ];
      state.invalid = [];
      for (const call of invalid) {
        try {
          const result = call();
          if (!(result instanceof Promise)) throw new Error("Expected promise");
          await result;
          state.invalid.push("resolved");
        } catch (e) {
          state.invalid.push(failure(e));
        }
      }
      state.invalidReady = getEventListeners(emitter, "ready").length;
      state.invalidError = getEventListeners(emitter, "error").length;
    }
    {
      const emitter = new EventEmitter();
      const controller = new AbortController();
      controller.signal.addEventListener("abort", ev => ev.stopImmediatePropagation());
      const pending = once(emitter, "ready", {signal:controller.signal});
      state.stopBeforeReady = getEventListeners(emitter, "ready").length;
      state.stopBeforeSignal = getEventListeners(controller.signal, "abort").length;
      controller.abort();
      await Promise.resolve();
      try {
        await pending;
        state.stopResult = "resolved";
      } catch (e) {
        state.stopResult = [e.name, e.code ?? null];
      }
      state.stopAfterReady = getEventListeners(emitter, "ready").length;
      state.stopAfterSignal = getEventListeners(controller.signal, "abort").length;
    }
    {
      const owner = new AbortController();
      const cancel = new AbortController();
      let late;
      owner.signal.addEventListener("abort", event => {
        event.stopImmediatePropagation();
        late = once(owner.signal, "abort", {signal: cancel.signal}).then(() => "resolved", err => err.code);
      }, {once:true});
      owner.abort();
      cancel.abort();
      state.lateAbort = await late;
    }
    {
      const target = new EventTarget();
      target.addEventListener("tick", e => e.stopImmediatePropagation(), {once:true});
      const pending = once(target, "tick");
      state.targetBefore = getEventListeners(target, "tick").length;
      target.dispatchEvent(new Event("tick"));
      const args = await pending;
      state.targetArgs = [args.length, args[0] instanceof Event, args[0]?.type ?? null];
      state.targetAfter = getEventListeners(target, "tick").length;
    }
    await Promise.resolve();
    {
      const emitter = new EventEmitter();
      let reads=0;
      const order=[];
      const waiting=once(emitter,"done",{get signal(){reads++;return undefined}});
      waiting.then(()=>order.push("resolved"));
      emitter.emit("done");
      Promise.resolve().then(()=>order.push("microtask"));
      await waiting;
      await Promise.resolve();
      state.signalReads=reads;
      state.order=order;
    }
    report({status:"PASS",state});
  })().catch(e=>report({status:"FAIL",error:String(e),stack:e.stack}));
}`;
type Packet = {
  status:string;
  state:{
    args:unknown[];
    abortResult:[string,string];
    invalid:unknown[];
    stopResult:[string,string];
    stopAfterReady:number;
    invalidError:number;
    invalidReady:number;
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
  assert.deepEqual(ref.state.args, [1, "two", "three"]);
  assert.equal(ref.state.abortResult[0], "AbortError");
  assert.equal(ref.state.abortResult[1], "ABORT_ERR");
  assert.deepEqual(ref.state.invalid[2], ["TypeError", "ERR_INVALID_ARG_TYPE"]);
  assert.deepEqual(ref.state.stopResult,["AbortError","ABORT_ERR"]);
  assert.equal(ref.state.stopAfterReady,0);
  assert.equal(ref.state.invalidReady,0);
  assert.equal(ref.state.invalidError,0);
  const actual = run(resolve(executable), [join(import.meta.dirname,"dist/bootstrap.js"), probe, join(dir,"app")]);
  assert.deepEqual(actual, ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref.state ?? {}).length}));
} finally { rmSync(dir, {recursive:true, force:true}); }
