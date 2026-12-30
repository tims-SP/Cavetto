// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-timer-abort-stop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const t=process.getBuiltinModule('timers/promises');
const {getEventListeners}=process.getBuiltinModule('events');
async function run(){
  const results={};
  const a = new AbortController();
  const b = new AbortController();
  const resource = {};
  a.signal.addEventListener("abort", event => event.stopImmediatePropagation(), {once:true});
  const combined = AbortSignal.any(new Set([a.signal, b.signal]));
  const finished = process.getBuiltinModule("util").aborted(a.signal, resource);
  const cause = new Error("cancelled");
  a.abort(cause);
  await finished;
  results.combined = [combined.aborted, combined.reason === cause, getEventListeners(b.signal, "abort").length];
  results.invalid = [];
  for(const fn of [
    () => AbortSignal.any([a.signal, null]), () => AbortSignal.any(new Array(1)),
    () => AbortSignal.any({}), () => AbortSignal.timeout("1"), () => AbortSignal.timeout(-1),
  ]){
    try { fn(); } catch (err) { results.invalid.push([err.name, err.code, err.message]); }
  }
  for (const kind of ['setImmediate','setTimeout','setInterval','scheduler.wait']) {
    const ac = new AbortController();
    const signal = ac.signal;
    const reason = new Error('stop');
    signal.addEventListener('abort', (e) => e.stopImmediatePropagation(), {once:true});
    let second = 0;
    signal.addEventListener('abort', () => { second += 1; }, {once:true});
    const handle = kind === 'setImmediate' ? t.setImmediate(undefined,{signal})
      : kind === 'setTimeout' ? t.setTimeout(20, undefined, {signal})
      : kind === 'setInterval' ? t.setInterval(20, undefined, {signal})
      : t.scheduler.wait(20, {signal});
    const promise = kind === 'setInterval' ? handle.next() : handle;
    ac.abort(reason);
    let code, causeIsReason;
    try { await promise; } catch (err) { code = err.code; causeIsReason = err.cause === reason; }
    if (kind === 'setInterval') await handle.return();
    results[kind] = {
      code,
      causeIsReason,
      abortEvents: second,
      listenersAfter: getEventListeners(signal,'abort').length,
    };
  }
  {
    const ac = new AbortController();
    const signal = ac.signal;
    const it = t.setInterval(20, undefined, {signal});
    await it.next();
    const returnResult = await it.return();
    results.cleanup = { returnResult, listenersAfter: getEventListeners(signal,'abort').length };
  }
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(results)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
}
run().catch(err=>{
  const answer=JSON.stringify({status:"FAIL",payload:String(err&&err.stack||err)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
  process.exitCode=1;
});`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1600));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  for (const kind of ['setImmediate','setTimeout','setInterval','scheduler.wait']) {
    assert.deepEqual(ref[kind],{code:'ABORT_ERR',causeIsReason:true,abortEvents:0,listenersAfter:1});
  }
  assert.deepEqual(ref.combined,[true,true,0]);
  assert.equal(ref.invalid.length,5);
  assert.deepEqual(ref.cleanup,{returnResult:{done:true},listenersAfter:0});
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",keys:Object.keys(ref)}));
}finally{rmSync(dir,{recursive:true,force:true})}
