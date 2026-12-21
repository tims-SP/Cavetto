// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-timer-promisify-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
async function run(){const results={};
const timers=process.getBuiltinModule('timers');
const t=process.getBuiltinModule('timers/promises');
const {promisify}=process.getBuiltinModule('util');
const {setTimeout:setTimeoutPromise,setImmediate:setImmediatePromise}=t;
results.timeoutSameFn=promisify(timers.setTimeout)===setTimeoutPromise;
results.immediateSameFn=promisify(timers.setImmediate)===setImmediatePromise;
results.timeoutPromiseValue=await promisify(timers.setTimeout)(1,'timeout-value');
results.immediatePromiseValue=await promisify(timers.setImmediate)('immediate-value');
{
  const ac=new AbortController();
  const reason=new Error('aborted-cause');
  const p=promisify(timers.setTimeout)(50,'x',{signal:ac.signal});
  ac.abort(reason);
  try{await p;results.timeoutAbortCode=null;results.timeoutAbortCause=null;}
  catch(err){results.timeoutAbortCode=err.code;results.timeoutAbortCause=err.cause===reason;}
}
{
  const ac=new AbortController();
  const reason=new Error('immediate-cause');
  const p=promisify(timers.setImmediate)(undefined,{signal:ac.signal});
  ac.abort(reason);
  try{await p;results.immediateAbortCode=null;results.immediateAbortCause=null;}
  catch(err){results.immediateAbortCode=err.code;results.immediateAbortCause=err.cause===reason;}
}
for(const name of ['setTimeout','setImmediate','setInterval']){
  const d=Object.getOwnPropertyDescriptor(timers[name],promisify.custom);
  results[name+'Desc']=d?{getter:typeof d.get,enumerable:d.enumerable,configurable:d.configurable}:null;
}
const d=Object.getOwnPropertyDescriptor(timers,'promises');
results.promises=[timers.promises===t,typeof d.get,d.enumerable,d.configurable];
results.clearTimeoutName=timers.clearTimeout.name;
results.clearImmediateName=timers.clearImmediate.name;
results.clearIntervalName=timers.clearInterval.name;
results.clearTimeoutDistinct=timers.clearTimeout!==timers.clearImmediate&&timers.clearImmediate!==timers.clearInterval&&timers.clearTimeout!==timers.clearInterval;
await Promise.all([
  new Promise(done=>{
    const timeout=timers.setTimeout(function(){
      results.timeoutThis=this===timeout;
      done();
    },2);
    results.timeoutClass=timeout.constructor.name;
    timers.clearImmediate(timeout);
  }),
  new Promise(done=>{
    const immediate=timers.setImmediate(function(){
      results.immediateThis=this===immediate;
      done();
    });
    results.immediateClass=immediate.constructor.name;
    timers.clearTimeout(immediate);
  })
]);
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
  assert.equal(ref.timeoutSameFn,true);
  assert.equal(ref.immediateSameFn,true);
  assert.equal(ref.timeoutAbortCode,"ABORT_ERR");
  assert.equal(ref.immediateAbortCode,"ABORT_ERR");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",keys:Object.keys(ref)}));
}finally{rmSync(dir,{recursive:true,force:true})}
