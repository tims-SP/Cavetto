// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-timer-promises-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const {scheduler,setTimeout:promiseSetTimeout,setInterval:promiseSetInterval}=process.getBuiltinModule('timers/promises');
const {setTimeout:nodeSetTimeout}=process.getBuiltinModule('timers');

async function run(){
  const state={};

  // 1. Constructor error and identity
  try{
    new scheduler.constructor();
    state.constructorThrew=false;
  }catch(err){
    state.constructorThrew=true;
    state.constructorCode=err.code;
  }
  state.constructorName=scheduler.constructor.name;

  // 2. Invalid this errors
  for(const [name,fn,args] of [
    ["yield",scheduler.yield,[]],
    ["wait",scheduler.wait,[10]],
  ]){
    try{
      fn.call({},...args);
      state[name+"ThisThrew"]=false;
    }catch(err){
      state[name+"ThisThrew"]=true;
      state[name+"ThisCode"]=err.code;
      state[name+"ThisMessage"]=err.message;
    }
  }

  // 3. Timer invalid options
  try{
    await promiseSetTimeout(1,undefined,{signal:"not-a-signal"});
    state.invalidSignalThrew=false;
  }catch(err){
    state.invalidSignalThrew=true;
    state.invalidSignalCode=err.code;
  }
  try{
    await promiseSetTimeout(1,undefined,null);
    state.nullOptionsThrew=false;
  }catch(err){
    state.nullOptionsThrew=true;
    state.nullOptionsCode=err.code;
  }

  state.invalid=[];
  for(const args of [["x"],[null],[1,null,{ref:1}],[1,null,{signal:1}]]){
    const rejected=promiseSetTimeout(...args);
    try {await rejected;throw Error("expected rejection");}
    catch(e){state.invalid.push([e.code,e.message]);}
  }
  // 4. Timing: queueMicrotask vs yield
  const order=[];
  order.push("start");
  queueMicrotask(()=>order.push("microtask"));
  await scheduler.yield();
  order.push("after-yield");
  queueMicrotask(()=>order.push("post-microtask"));
  await new Promise(r=>nodeSetTimeout(r,0));
  order.push("after-timeout");
  state.yieldOrder=order;

  // 5. Pre-aborted signal reason
  const preAc=new AbortController();
  preAc.abort(new Error("custom-reason"));
  let preAbortErr=null;
  try{
    await scheduler.wait(10000,{signal:preAc.signal});
  }catch(err){
    preAbortErr=err;
  }
  state.preAbortedCode=preAbortErr&&preAbortErr.code;
  state.preAbortedMessage=preAbortErr&&preAbortErr.message;
  state.preAbortedReasonIsCustom=preAbortErr&&preAbortErr.cause===preAc.signal.reason;

  // 6. Interrupted interval partial iteration then abort
  const ac=new AbortController();
  const interval=promiseSetInterval(10,undefined,{signal:ac.signal});
  let iterations=0;
  try{
    for await(const _ of interval){
      iterations++;
      if(iterations===2)ac.abort();
    }
    state.intervalEndedCleanly=true;
  }catch(err){
    state.intervalEndedCleanly=false;
    state.intervalAbortCode=err.code;
    state.intervalAbortMessage=err.message;
  }
  state.intervalIterations=iterations;

  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
}
run().catch(err=>{
  const answer=JSON.stringify({status:"FAIL",payload:String(err&&err.stack||err)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
  process.exitCode=1;
});`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.equal(ref.constructorThrew,true);
  assert.equal(ref.constructorCode,"ERR_ILLEGAL_CONSTRUCTOR");
  assert.equal(ref.constructorName,"Scheduler");
  assert.equal(ref.yieldThisThrew,true);
  assert.equal(ref.waitThisThrew,true);
  assert.equal(ref.invalidSignalThrew,true);
  assert.equal(ref.nullOptionsThrew,true);
  assert.equal(ref.intervalEndedCleanly,false);
  assert.ok(ref.intervalIterations>=2);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",iterations:ref.intervalIterations}));
}finally{rmSync(dir,{recursive:true,force:true})}
