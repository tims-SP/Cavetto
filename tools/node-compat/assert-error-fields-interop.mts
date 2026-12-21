// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-assert-error-fields-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const assert=process.getBuiltinModule('assert');

function captureError(fn){
  try{ fn(); return {status:"PASS"}; }
  catch(err){
    const out={status:"FAIL",code:err.code,message:err.message,operator:err.operator};
    if(err instanceof Error&&err.name==="AssertionError")out.assertion=true;
    return out;
  }
}

function captureNested(fn){
  try{ return {status:"PASS",raw:fn()}; }
  catch(err){
    const out={status:"FAIL",code:err.code,message:err.message,operator:err.operator};
    if(err instanceof Error&&err.name==="AssertionError")out.assertion=true;
    return out;
  }
}

function captureThrowsMessage(fn){
  try{ assert.throws(fn,{operator:"throws",message:""}); return {status:"PASS"}; }
  catch(err){ return {status:"FAIL",raw:err.message,code:err.code,operator:err.operator}; }
}

const state={};
const sym=Symbol("hidden");

function makeErr(marker){
  const e=new TypeError("problem");
  e.b=marker;
  e.a=1;
  return e;
}

function hiddenErr(marker,hidden){
  const e=new TypeError("problem");
  e.z=marker;
  Object.defineProperty(e,"a",{value:hidden,enumerable:false,writable:true,configurable:true});
  return e;
}

function symbolErr(marker,symValue){
  const e=new TypeError("problem");
  e.b=marker;
  e.a=1;
  e[sym]=symValue;
  return e;
}

function quotedErr(marker){
  const e=new TypeError("problem");
  e["a b"]=marker;
  e["x-y"]=1;
  e["0"]=2;
  return e;
}

state.markerMismatch=captureError(()=>assert.deepStrictEqual(makeErr("one"),makeErr("two")));
state.markerEqual=captureError(()=>assert.deepStrictEqual(makeErr("one"),makeErr("one")));
state.strictDeepEqualMismatch=captureError(()=>assert.strict.deepEqual(makeErr("one"),makeErr("two")));
state.strictDeepEqualEqual=captureError(()=>assert.strict.deepEqual(makeErr("one"),makeErr("one")));
state.hiddenMismatch=captureError(()=>assert.deepStrictEqual(hiddenErr("one",1),hiddenErr("one",2)));
state.hiddenEqual=captureError(()=>assert.deepStrictEqual(hiddenErr("one",1),hiddenErr("one",1)));
state.symbolMismatch=captureError(()=>assert.deepStrictEqual(symbolErr("one",1),symbolErr("one",2)));
state.symbolEqual=captureError(()=>assert.deepStrictEqual(symbolErr("one",1),symbolErr("one",1)));
state.quotedMismatch=captureError(()=>assert.deepStrictEqual(quotedErr("one"),quotedErr("two")));
state.quotedEqual=captureError(()=>assert.deepStrictEqual(quotedErr("one"),quotedErr("one")));
// Top-level Error diffs omit engine-generated stacks. Also cover user
// messages supplied as errors, which must be rethrown unchanged.
const sentinel=new Error("caller");
try {assert.deepStrictEqual(makeErr("a"),makeErr("b"),sentinel)}
catch(e){state.sameMessage=e===sentinel}
const plain=()=>Object.assign(new TypeError("problem"),{"foo bar":1,[sym]:false});
state.mixed=captureError(()=>assert.deepStrictEqual(plain(),makeErr("one")));
state.cause=captureError(()=>assert.deepStrictEqual(
  Object.assign(makeErr("one"),{cause:1}), Object.assign(makeErr("one"),{cause:2})));
state.record=captureError(()=>assert.deepStrictEqual(
  makeErr({nested:1}),makeErr({nested:2})));
state.notDeepStrictEqualMismatch=captureError(()=>assert.notDeepStrictEqual(makeErr("one"),makeErr("one")));
state.notDeepStrictEqualEqual=captureError(()=>assert.notDeepStrictEqual(makeErr("one"),makeErr("two")));
state.nestedThrows=captureNested(()=>assert.throws(()=>assert.deepStrictEqual(makeErr("one"),makeErr("two")),{operator:"throws",message:""}));
state.nestedThrowsRaw=captureThrowsMessage(()=>assert.deepStrictEqual(makeErr("one"),makeErr("two")));
state.nestedThrowsNested=captureThrowsMessage(()=>assert.throws(()=>assert.deepStrictEqual({a:1},{a:2}),{operator:"throws",message:""}));
state.nestedThrowsSame=captureThrowsMessage(()=>assert.deepStrictEqual(makeErr("one"),makeErr("one")));


const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else{
  console.log("result="+answer);
}`;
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
  assert.equal(ref.sameMessage,true);
  assert.equal(ref.markerMismatch.code,"ERR_ASSERTION");
  assert.equal(ref.symbolMismatch.code,"ERR_ASSERTION");
  assert.equal(ref.hiddenMismatch.status,"PASS");
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",pairs:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
