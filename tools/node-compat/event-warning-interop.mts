// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-event-warning-interop-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const state={};
const events=process.getBuiltinModule('events');
const {EventEmitter,getMaxListeners,setMaxListeners,addAbortListener}=events;
const warnings=[];
process.on('warning',w=>warnings.push({
  name:w.name,
  count:w.count,
  type:String(w.type),
  message:w.message,
  expectedEmitter:w.emitter===ee || w.emitter===eef,
  expectedTarget:w.target===et || w.target===et2,
  expectedSignal:w.target===ac2.signal
}));
const noop=()=>{};

// EventEmitter: once + prependOnceListener, symbols/null
class Sample extends EventEmitter {}
const ee=new Sample();

ee.setMaxListeners(1);
const sym=Symbol('sym');

ee.once(sym,noop);
ee.prependOnceListener(sym,noop);
const eeCount=ee.listenerCount(sym);
state.eeAfterAdds={count:eeCount,warnings:warnings.length};

// removeAllListeners re-arm
ee.removeAllListeners(sym);
ee.once(sym,noop);
ee.once(sym,noop);
state.eeAfterRearm={warnings:warnings.length,last:warnings[warnings.length-1]?.message};

// separate events
ee.removeAllListeners();
ee.once('a',noop);
ee.once('a',noop);
const warningsA=warnings.length;
ee.once('b',noop);
ee.once('b',noop);
state.eeSeparate={afterA:warningsA,afterB:warnings.length,types:warnings.slice(warningsA).map(w=>w.type)};

// repeated adds past limit
ee.removeAllListeners();
state.eeRepeatedCounts=[];
for(const _ of [1,2,3,4,5]){ee.on('r',noop);state.eeRepeatedCounts.push(warnings.length);}

// fractional and zero limits
const eef=new EventEmitter();
eef.setMaxListeners(1.5);
eef.on('x',noop);
eef.on('x',noop);
state.eeFractional=eef.listenerCount('x');
eef.removeAllListeners();
eef.setMaxListeners(0);
eef.on('x',noop);
eef.on('x',noop);
state.eeZero={warnings:warnings.length};
ee.removeAllListeners();
ee.setMaxListeners(1);
ee.on(null,noop);
ee.on(null,noop);
state.eeNull=warnings[warnings.length-1]?.message ?? null;

// EventTarget: foo duplicate ignored and different capture registrations
const et=new EventTarget();

setMaxListeners(1,et);
et.addEventListener('foo',noop);
et.addEventListener('foo',noop);
state.etDuplicate={warnings:warnings.length};
et.addEventListener('foo',noop,{capture:true});
state.etDifferentCapture={warnings:warnings.length,last:warnings[warnings.length-1]?.message ?? null};

// EventTarget: two event names, reset with events.setMaxListeners
const et2=new EventTarget();
events.setMaxListeners(1,et2);
const beforeNames=warnings.length;
et2.addEventListener('a',()=>{});
et2.addEventListener('a',()=>{});
const afterA=warnings.length;
et2.addEventListener('b',()=>{});
et2.addEventListener('b',()=>{});
state.etTwoNames={before:beforeNames,afterA,afterB:warnings.length,types:warnings.slice(afterA).map(w=>w.type)};
events.setMaxListeners(2,et2);
et2.addEventListener('b',()=>{});
state.etReset={warningsAfterReset:warnings.length,count:getMaxListeners(et2)};

// AbortSignal default and explicit limit
const ac=new AbortController();

const signalDefault=getMaxListeners(ac.signal);
const defaultWarnings=warnings.length;
for(let i=0;i<12;i++)addAbortListener(ac.signal,()=>{});
state.signalDefault={limit:signalDefault,warnings:warnings.length-defaultWarnings};

const ac2=new AbortController();
setMaxListeners(1,ac2.signal);
const ac2Before=warnings.length;
ac2.signal.addEventListener("abort",()=>{});
ac2.signal.addEventListener("abort",()=>{});
state.signalExplicit={limit:getMaxListeners(ac2.signal),warnings:warnings.length-ac2Before,last:warnings[warnings.length-1]?.message ?? null};

const errors=[];
for(const invalid of [NaN,-1,"3",null]){
  for(const apply of [v=>ee.setMaxListeners(v),v=>events.defaultMaxListeners=v]){
    try { apply(invalid); } catch(e) { errors.push([e.name,e.code,e.message]); }
  }
}
state.errors=errors;
state.syncWarnings=warnings.length;
setImmediate(()=>{
  state.records=warnings;
  const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
  if(typeof cavettoEmit==='function'){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
});`;
function run(cmd: string, args: string[], cwd: string) {
  const r = spawnSync(cmd, args, {
    cwd, encoding: "utf8", timeout: 15000,
    env: {...process.env, NODE_OPTIONS: "", BENCH_DENY: "1", BENCH_APP_FILES: "1"}
  });
  const line = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && line, r.error?.message ?? (r.stdout + r.stderr).slice(0, 1200));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  writeFileSync(probe, script);
  const ref = run(process.execPath, [probe], dir);
  const actual = run(resolve(executable), [join(import.meta.dirname, "dist/bootstrap.js"), probe, join(dir, "app")], dir);
  assert.equal(ref.syncWarnings,0);
  assert.equal(ref.records.length,11);
  assert.deepEqual(actual, ref);
  console.log(JSON.stringify({status: "PASS", warnings: actual.records.length}));
} finally { rmSync(dir, {recursive: true, force: true}); }
