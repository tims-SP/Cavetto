// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-diff-input-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
{
  const diff=process.getBuiltinModule("util").diff;
  const trace=[];
  const inputs=[
    ["string-basic","alpha","beta"],
    ["string-empty-both","",""],
    ["string-empty-left","","abc"],
    ["string-empty-right","abc",""],
    ["string-equal","same","same"],
    ["array-equal",["1","2","3"],["1","2","3"]],
    ["array-disjoint",["1","2","3"],["4","5","6"]],
    ["array-common-prefix-suffix",["1","2","3","4","5"],["1","2","9","4","5"]],
    ["array-duplicated-tokens",["1","1","2","2","3"],["1","2","1","2","3"]],
    ["array-empty-both",[],[]],
    ["array-empty-left",[],["1","2"]],
    ["array-empty-right",["1","2"],[]],
    ["string-emoji","a😀b","a😃b"],
    ["array-emoji",["a","😀","b"],["a","😃","b"]],
    ["invalid-mismatched-types-array-left",[1,2],"12"],
    ["invalid-mismatched-types-string-left","12",[1,2]],
    ["invalid-null-left",null,"a"],
    ["invalid-null-right","a",null],
    ["invalid-undefined-left",undefined,"a"],
    ["invalid-undefined-right","a",undefined],
    ["invalid-number-left",1,"a"],
    ["invalid-number-right","a",1],
  ];
  for(const [label,a,b] of inputs){
    try {trace.push([label,diff(a,b)]);}
    catch(e){trace.push([label,e.name,e.code,e.message]);}
  }
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(trace)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
}
`;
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
  assert.equal(ref.length,22);
  assert.deepEqual(ref[1],["string-empty-both",[]]);
  assert.deepEqual(ref[5],["array-equal",[[0,"1"],[0,"2"],[0,"3"]]]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
