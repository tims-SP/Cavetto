// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-assert-negative-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const assert=process.getBuiltinModule('assert');

function capture(fn){
  try{ fn(); return {status:"PASS"}; }
  catch(err){ return {status:"FAIL",code:err.code,operator:err.operator,message:err.message,generatedMessage:err.generatedMessage}; }
}

const state={};
const same={x:1};
const pairs=[
  ["shortString","abc","abc"],
  ["longString","abcd","abcd"],
  ["zero",0,0],
  ["zeroVsFalse",0,false],
  ["invalidDate",new Date(NaN),new Date(NaN)],
  ["validDate",new Date(0),new Date(0)],
  ["multiLine",{a:{b:1,c:2}},{a:{b:1,c:2}}],
  ["sameReference",same,same],
  ["array",[1,2],[1,2]],
  ["customString",1,1,"custom"],
  ["customError",1,1,new Error("custom")],
];

for(const [name,a,b,msg] of pairs){
  state[name]={
    notDeepStrictEqual:capture(()=>assert.notDeepStrictEqual(a,b,msg)),
    notStrictEqual:capture(()=>assert.notStrictEqual(a,b,msg)),
  };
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
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",pairs:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}

