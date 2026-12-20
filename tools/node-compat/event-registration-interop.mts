// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-registration-interop-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const state={};
const capture=f=>{try{const value=f();return {ok:true,value};}catch(e){return {ok:false,name:e.name,code:e.code??null,message:e.message};}};
state.captureBooleanAndOptions = capture(()=>{
  const target=new EventTarget();const log=[];
  const ev=new Event("t");
  target.addEventListener("t",e=>log.push("bool-capture"),true);
  target.addEventListener("t",e=>log.push("opts-capture"),{capture:true});
  target.addEventListener("t",e=>log.push("opts-nocapture"),{capture:false});
  target.dispatchEvent(ev);
  target.removeEventListener("t",function(){},true);
  target.removeEventListener("t",e=>log.push("bool-capture"),false);
  target.dispatchEvent(ev);
  return log;
});
state.sameListenerCaptureKey = capture(()=>{
  const target=new EventTarget();let hits=0;const fn=()=>hits++;
  target.addEventListener("k",fn,true);
  target.addEventListener("k",fn,false);
  target.dispatchEvent(new Event("k"));
  target.removeEventListener("k",fn,true);
  target.dispatchEvent(new Event("k"));
  return {hits};
});
state.duplicate = capture(()=>{
  const target=new EventTarget();let hits=0;const fn=()=>hits++;
  target.addEventListener("d",fn);
  target.addEventListener("d",fn);
  target.dispatchEvent(new Event("d"));
  target.removeEventListener("d",fn);
  target.dispatchEvent(new Event("d"));
  return {hits};
});
state.handleEventListener = capture(()=>{
  const target=new EventTarget();const log=[];
  const obj={handleEvent(e){log.push({type:e.type,target:e.target===target});}};
  target.addEventListener("h",obj);
  target.dispatchEvent(new Event("h"));
  target.removeEventListener("h",obj);
  target.dispatchEvent(new Event("h"));
  return log;
});
state.invalidNumericListener = capture(()=>{
  const target=new EventTarget();const results=[];
  for(const value of [1,0,-1,1.5,NaN,Infinity]) {
    const r=capture(()=>{target.addEventListener("n",value);target.dispatchEvent(new Event("n"));});
    results.push({value:String(value),ok:r.ok,name:r.name,code:r.code});
  }
  return results;
});
state.nullListener = capture(()=>{
  const target=new EventTarget();
  const add=capture(()=>target.addEventListener("x",null));
  const remove=capture(()=>target.removeEventListener("x",null));
  const dispatch=capture(()=>target.dispatchEvent(new Event("x")));
  return {add,remove,dispatch};
});
state.invalidOptions = capture(()=>{
  const target=new EventTarget();const fn=()=>{};const results=[];
  for(const value of [1,"str",true,false,()=>{},Symbol("s"),1n]) {
    const r=capture(()=>target.addEventListener("o",fn,value));
    results.push({type:typeof value,ok:r.ok,name:r.name,code:r.code});
  }
  return results;
});
state.once = capture(()=>{
  const target=new EventTarget();let hits=0;const ev=new Event("once");
  target.addEventListener("once",()=>hits++,{once:true});
  const first=target.dispatchEvent(ev);
  const second=target.dispatchEvent(ev);
  return {hits,first,second};
});
state.removalDuringDispatch = capture(()=>{
  const target=new EventTarget();const log=[];
  const first=e=>{log.push("first");target.removeEventListener("r",second);};
  const second=e=>log.push("second");
  target.addEventListener("r",first);
  target.addEventListener("r",second);
  target.dispatchEvent(new Event("r"));
  target.dispatchEvent(new Event("r"));
  return log;
});
state.abort = capture(()=>{
  const target=new EventTarget();const log=[];const controller=new AbortController();
  const fn=e=>log.push("called");
  target.addEventListener("a",fn,{signal:controller.signal});
  target.dispatchEvent(new Event("a"));
  controller.abort();
  target.dispatchEvent(new Event("a"));
  const already=new AbortController();already.abort();
  target.addEventListener("a2",e=>log.push("never"),{signal:already.signal});
  target.dispatchEvent(new Event("a2"));
  return log;
});
state.wrongThisErrors = capture(()=>{
  const results={};
  const fn=()=>{};
  results.addEventListenerNoCall=capture(()=>EventTarget.prototype.addEventListener.call({}, "x", fn));
  results.removeEventListenerNoCall=capture(()=>EventTarget.prototype.removeEventListener.call({}, "x", fn));
  results.dispatchEventNoCall=capture(()=>EventTarget.prototype.dispatchEvent.call({}, new Event("x")));
  results.addEventListenerNullThis=capture(()=>EventTarget.prototype.addEventListener.call(null, "x", fn));
  results.dispatchEventWrongArg=capture(()=>new EventTarget().dispatchEvent({}));
  return results;
});
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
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
  assert.equal(ref.invalidNumericListener.value[0].code,"ERR_INVALID_ARG_TYPE");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
