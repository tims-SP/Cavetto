// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-cleanup-interop-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {on,getEventListeners,EventEmitter}=process.getBuiltinModule("events");
const state={};
const capture=f=>{try{const value=f();return {ok:true,value};}catch(e){return {ok:false,name:e.name,code:e.code??null,message:e.message};}};
const abortCount=signal=>getEventListeners(signal,"abort").length;
state.listenerSnapshotIsCopy=capture(()=>{
  const target=new EventTarget();const log=[];
  const fn=e=>log.push("first");
  const other=e=>log.push("other");
  target.addEventListener("s",fn);
  target.addEventListener("s",other);
  const snapshot=getEventListeners(target,"s");
  const before=snapshot.length;
  target.removeEventListener("s",other);
  const after=getEventListeners(target,"s").length;
  snapshot[0]();snapshot[1]();
  target.dispatchEvent(new Event("s"));
  return {before,after,log};
});
state.duplicateCaptureVariations=capture(()=>{
  const target=new EventTarget();const log=[];
  const fn=e=>log.push("fn");
  target.addEventListener("c",fn,true);
  target.addEventListener("c",fn,true);
  target.addEventListener("c",fn,{capture:true,once:true});
  target.addEventListener("c",fn,false);
  target.addEventListener("c",fn,{capture:false,once:true});
  const snapshot=getEventListeners(target,"c").length;
  target.dispatchEvent(new Event("c"));
  const afterFirst=getEventListeners(target,"c").length;
  target.dispatchEvent(new Event("c"));
  const afterSecond=getEventListeners(target,"c").length;
  return {snapshot,afterFirst,afterSecond,log};
});
state.onceListenerCallbackIdentity=capture(()=>{
  const target=new EventTarget();const log=[];
  const controller=new AbortController();
  const fn=e=>log.push({type:e.type,target:e.target===target});
  target.addEventListener("o",fn,{once:true,signal:controller.signal});
  const listed=getEventListeners(target,"o");
  const identity=listed[0]===fn;
  target.dispatchEvent(new Event("o"));
  target.dispatchEvent(new Event("o"));
  const remaining=getEventListeners(target,"o").length;
  const signalListeners=abortCount(controller.signal);
  return {identity,remaining,signalListeners,log};
});
state.removalDuringDispatch=capture(()=>{
  const target=new EventTarget();const log=[];
  const first=e=>{log.push("first");target.removeEventListener("r",second);};
  const second=e=>log.push("second");
  const third=e=>{log.push("third");target.removeEventListener("r",third);target.addEventListener("r",fourth);};
  const fourth=e=>log.push("fourth");
  target.addEventListener("r",first);
  target.addEventListener("r",second);
  target.addEventListener("r",third);
  target.dispatchEvent(new Event("r"));
  target.dispatchEvent(new Event("r"));
  return {log,listeners:getEventListeners(target,"r").length};
});
const signalModes=["remove","once","duplicate","signal","before","readd","other","stop"];
for(const mode of signalModes){
  const a=new AbortController();
  const b=new AbortController();
  const target=new EventTarget();
  const fn=()=>{};
  const snapshot=()=>[getEventListeners(target,"a").length,getEventListeners(a.signal,"abort").length,getEventListeners(b.signal,"abort").length];
  const trace=[];
  if(mode==="before") a.abort();
  if(mode==="stop"){
    const blocker=e=>e.stopImmediatePropagation();
    a.signal.addEventListener("abort",blocker);
  }
  trace.push(snapshot());
  target.addEventListener("a",fn,{signal:a.signal,once:mode==="once"});
  trace.push(snapshot());
  if(mode==="remove"||mode==="readd") target.removeEventListener("a",fn);
  if(mode==="once") target.dispatchEvent(new Event("a"));
  if(mode==="duplicate") target.addEventListener("a",fn,{signal:a.signal});
  if(mode==="other") target.addEventListener("a",fn,{signal:b.signal});
  if(mode==="readd") target.addEventListener("a",fn);
  trace.push(snapshot());
  a.abort();
  trace.push(snapshot());
  b.abort();
  trace.push(snapshot());
  state[mode]=trace;
}
state.invalidSignal=[null,1,{},false].map(signal=>capture(()=>{
  new EventTarget().addEventListener("test",()=>{},{signal});
}));
state.badTarget=capture(()=>{
  try{getEventListeners("bad","x")}catch(e){return [e.name,e.code,e.message,String(e)]}
});
(async()=>{
const mods=["EventTarget","EventEmitter"];
for(const mod of mods){
  for(const mode of ["return","throw","abort","stop"]){
    const sentinel=new Error("sentinel");
    sentinel.code="ESENTINEL";
    const source=mod==="EventTarget"?new EventTarget():new EventEmitter();
    const ctrl=new AbortController();
    const sig=ctrl.signal;
    if(mode==="stop") sig.addEventListener("abort",event=>event.stopImmediatePropagation());
    const counts=[];
    const snapshot=()=>counts.push([abortCount(sig),getEventListeners(source,"data").length]);
    snapshot();
    const it=on(source,"data",{signal:sig});
    snapshot();
    const pending=it.next().then(v=>v.done,e=>[e===sentinel,e.name,e.code]);
    let result;
    if(mode==="return") result=it.return();
    else if(mode==="throw") result=it.throw(sentinel);
    else ctrl.abort();
    snapshot();
    await Promise.resolve();
    snapshot();
    state[mod+":"+mode]={counts,value:await pending,result:await result};
  }
}
const iterator=on(new EventEmitter(),"x");
state.missingError=capture(()=>iterator.throw());
await iterator.return();
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);
})();`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.equal(ref.missingError.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.badTarget.value[1],"ERR_INVALID_ARG_TYPE");
  assert.equal(ref["EventTarget:throw"].value[0],true);
  assert.equal(ref["EventEmitter:stop"].value[2],"ABORT_ERR");
  assert.equal(ref["EventTarget:stop"].counts[2][1],0);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
