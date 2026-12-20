// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-assert-async-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const assert=process.getBuiltinModule('assert');

const invalidThenable={
  then:(fulfill,reject)=>{fulfill();},
};

const invalidThenableFunc=()=>{
  function f(){}
  f.then=(fulfill,reject)=>{fulfill();};
  f.catch=()=>{};
  return f;
};

async function settle(p){
  try{await p;return {status:"FULFILLED"};}
  catch(err){return {status:"REJECTED",code:err&&err.code,name:err&&err.name,
    message:err&&err.message,operator:err&&err.operator,generated:err&&err.generatedMessage};}
}

async function run(){
  const state={};

  // 1. rejects fulfilled cases
  const rejectingFn=async()=>assert.fail();
  state.rejectsFn=[await settle(assert.rejects(rejectingFn,{code:"ERR_ASSERTION"}))];
  state.rejectsPromise=[await settle(assert.rejects(rejectingFn(),{code:"ERR_ASSERTION"}))];
  state.rejectsFulfilledPromise=[await settle(assert.rejects(Promise.resolve(),{}))];
  state.rejectsFulfilledAsync=[await settle(assert.rejects(async()=>{},{}))];

  // 2. invalid thenables for rejects
  state.rejectsInvalidThenable=await settle(assert.rejects(invalidThenable,{}));
  state.rejectsInvalidThenableFunc=await settle(assert.rejects(invalidThenableFunc,{}));
  state.rejectsValidThenable=await settle(assert.rejects(
    {then:(fulfill,reject)=>reject({code:"FAIL"}),catch:()=>{}},{code:"FAIL"}));

  // 3. validation predicate inspects result
  const err=new Error("foobar");
  const validate=()=>"baz";
  state.validateResult=await settle(assert.rejects(Promise.reject(err),validate));

  // 4. sync thrown error propagation
  const THROWN_ERROR=new Error("thrown-sync");
  try{
    await assert.rejects(()=>{throw THROWN_ERROR;},{});
    state.syncThrownIdentity=false;
  }catch(err2){
    state.syncThrownIdentity=err2===THROWN_ERROR;
  }

  // 5. error identity from rejects(Error)
  const identityErr=new Error("identity");
  try{
    await assert.rejects(Promise.reject(identityErr),{code:"FOO"});
    state.errorIdentity="resolved";
  }catch(err3){
    state.errorIdentity=(err3&&err3.actual===identityErr)&&(err3.message!=="");
  }

  // 6. throws vs async rejection
  let returned;
  let throwsThrew=false;
  try{returned=assert.rejects("fail",{});}
  catch(err4){throwsThrew=true;}
  state.throwsVsRejectThrowsSync=throwsThrew;
  state.rejectsInvalidString=await settle(returned);

  // 7. doesNotReject
  state.doesNotRejectInvalidThenable=await settle(assert.doesNotReject(invalidThenable));
  state.doesNotRejectInvalidThenableFunc=await settle(assert.doesNotReject(invalidThenableFunc));
  state.doesNotRejectMap=await settle(assert.doesNotReject(()=>new Map()));
  state.doesNotRejectSyncFn=await settle(assert.doesNotReject(()=>assert.fail()));
  state.doesNotRejectAsync=await settle(assert.doesNotReject(rejectingFn,()=>true));
  state.doesNotRejectNumber=await settle(assert.doesNotReject(123));

  state.unwantedMessage=await settle(assert.doesNotReject(Promise.reject(new Error("bad")),"explanation"));
  state.missingClass=await settle(assert.rejects(Promise.resolve(),{name:"Error"}));
  state.predicate=await settle(assert.rejects(Promise.reject(3),()=>false));

  // 8. ordering microtask
  const order=[];
  order.push("start");
  const p1=assert.rejects(rejectingFn,{code:"ERR_ASSERTION"});
  order.push("created");
  p1.then(()=>order.push("resolved-after"));
  await null;
  order.push("microtask");
  await p1;
  order.push("end");
  state.order=order;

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
  assert.equal(ref.order[ref.order.length-1],"end");
  assert.ok(ref.rejectsFulfilledPromise[0].status==="REJECTED");
  assert.ok(ref.doesNotRejectAsync.status==="REJECTED");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",order:ref.order}));
}finally{rmSync(dir,{recursive:true,force:true})}
