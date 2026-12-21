// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-rejection-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const events=[];
const expected=new Error("expected");
let promise;
process.on("unhandledRejection",(reason,p)=>{events.push(["unhandled",reason===expected,p===promise]);});
process.on("rejectionHandled",p=>{events.push(["handled",p===promise]);});
const early=Promise.reject(new Error("early"));
Promise.resolve().then(()=>{early.catch(()=>{});events.push(["microtask"]);});
promise=Promise.reject(expected);
if(!process.getBuiltinModule("util/types").isPromise(promise))throw Error("promise class");
process.nextTick(()=>events.push(["tick"]));
setImmediate(()=>{
  events.push(["immediate"]);
  promise.catch(()=>{});
  setImmediate(()=>{
    const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(events)});
    if(typeof cavettoEmit==="function"){
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
    }else{
      console.log("result="+answer);
    }
  });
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
  assert.deepEqual(ref,[["tick"],["microtask"],["unhandled",true,true],["immediate"],["handled",true]]);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepStrictEqual(actual,ref);
  const batch=script.slice(0,script.indexOf("const expected="))+`
const first=Promise.reject("first");
Promise.reject("second");
process.on("unhandledRejection",(reason,p)=>{
  events.push(reason);
  process.nextTick(()=>events.push("tick-"+reason));
  Promise.resolve().then(()=>events.push("micro-"+reason));
  if (p===first) first.catch(()=>{});
});
process.on("rejectionHandled",()=>events.push("handled"));
setImmediate(()=>{`+script.slice(script.indexOf("    const answer="),script.lastIndexOf("  });"))+"});";
  writeFileSync(probe,batch);
  const batchRef=run(process.execPath,[probe],dir);
  assert.deepEqual(batchRef,["first","second","tick-first","tick-second","micro-first","micro-second","handled"]);
  assert.deepEqual(run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir),batchRef);
  writeFileSync(probe,'Promise.reject(new Error("no observer"));');
  for (const [cmd,args] of [[process.execPath,[probe]],[resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]]] as const) {
    const r=spawnSync(cmd,args,{cwd:dir,encoding:"utf8",timeout:15000,
      env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
    assert.ok(!r.error && r.status!==null && r.status!==0, r.stdout+r.stderr);
    assert.match(r.stdout+r.stderr,/no observer|unhandled Promise rejection/);
  }
  console.log(JSON.stringify({status:"PASS",events:actual,batch:batchRef,noListener:"fatal"}));
}finally{rmSync(dir,{recursive:true,force:true})}
