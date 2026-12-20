// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-assert-match-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const assert=process.getBuiltinModule('assert');

function capture(fn){
  try{ fn(); return {status:"PASS"}; }
  catch(err){ return {status:"FAIL",code:err.code,name:err.name,message:err.message,generatedMessage:err.generatedMessage}; }
}

const state={};
const invalid=[["null",null],["number",42],["string","/a/"],["undefined",undefined],["boolean",true],["object",{}],["array",[]],["proto",RegExp.prototype],["symbol",Symbol("test")]];

state.matchValid=capture(()=>assert.match("abc",/b/));
state.doesNotMatchValid=capture(()=>assert.doesNotMatch("abc",/z/));
for(const [name,value] of invalid){
  state["matchInvalid_"+name]=capture(()=>assert.match("abc",value));
  state["doesNotMatchInvalid_"+name]=capture(()=>assert.doesNotMatch("abc",value));
  state["strictMatchInvalid_"+name]=capture(()=>assert.strict.match("abc",value));
  state["strictDoesNotMatchInvalid_"+name]=capture(()=>assert.strict.doesNotMatch("abc",value));
  const nonStrict=new assert.Assert({strict:false});
  state["nonStrictMatchInvalid_"+name]=capture(()=>nonStrict.match("abc",value));
  state["nonStrictDoesNotMatchInvalid_"+name]=capture(()=>nonStrict.doesNotMatch("abc",value));
}

state.assertFunctionIsStrict=assert===assert.strict;
state.matchSameFunction=assert.match===assert.strict.match;
state.doesNotMatchSameFunction=assert.doesNotMatch===assert.strict.doesNotMatch;

for (const diff of ["invalid",null,42,"",false,{}]) {
  state["badDiff_"+String(diff)]=capture(()=>new assert.Assert({diff}));
}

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
  assert.equal(ref.matchValid.status,"PASS");
  assert.equal(ref.matchInvalid_string.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.badDiff_invalid.code,"ERR_INVALID_ARG_VALUE");
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",pairs:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
