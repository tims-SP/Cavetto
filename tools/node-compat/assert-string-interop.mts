// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-assert-string-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const assert=process.getBuiltinModule('assert');
const util=process.getBuiltinModule('util');

const state={};

function summarize(err){
  const msg=String(err.message);
  const inspected=util.inspect(err);
  const tailLen=35;
  const head=msg.slice(0,tailLen);
  const tail=msg.slice(Math.max(0,msg.length-tailLen));
  return {
    head,
    tail,
    messageLength:msg.length,
    lines:msg.split("\n").length,
    actualField:inspected.match(/actual: '([^']*)'/)?.[1].length,
    expectedField:inspected.match(/expected: '([^']*)'/)?.[1].length,
  };
}
for(const diff of ["simple","full"]){
  const a=new assert.Assert({diff,strict:false});
  for(const method of ["strictEqual","notStrictEqual","deepEqual"]){
    for(const [n,suffix] of [[513,""],[1024,""],[10000,""],[39,"\n"],[50,"\n"],[51,"\n"],[100,"\n"]]){
      const left=("A"+suffix).repeat(n);
      const right=method==="notStrictEqual"?left:("B"+suffix).repeat(n);
      try { a[method](left,right); throw Error("missing assertion"); }
      catch(err) {
        if (err.code!=="ERR_ASSERTION"||err.actual!==left||err.expected!==right||err.diff!==diff) throw err;
        state[diff+method+n]=summarize(err);
      }
    }
  }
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
  assert.equal(ref.fullstrictEqual100.lines,204);
  assert.equal(ref.simplenotStrictEqual51.lines,50);
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}

