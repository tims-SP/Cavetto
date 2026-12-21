// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-buffer-concat-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const B=process.getBuiltinModule("buffer").Buffer;
function errOf(fn){try{fn();return null}catch(e){return {code:e?.code??null,type:e instanceof RangeError?"range":e?.name??"unknown"}}}
function snap(buf){const a=[];for(let i=0;i<buf.length;i++)a.push(buf[i]);return a}
const listErr=errOf(()=>B.concat([B.from([1]),{},B.from([2])]));
const nonNumber=errOf(()=>B.concat([B.from([1])],"3"));
const range=errOf(()=>B.concat([B.from([1])],-1));
const trunc=B.concat([B.from([1,2,3])],2);
const zeroFill=B.concat([trunc],6);
const empty=B.concat([]);
const a=B.from([1,2,3]);const b=B.from([4,5]);const cat=B.concat([a,b]);a[0]=9;b[1]=8;
const ta=new Uint8Array(8);ta.set([10,20,30,40,50,60],2);
const view=ta.subarray(2,5);
const tcat=B.concat([view]);
const tcat2=B.concat([ta.subarray(1,4)]);ta[1]=99;
const payload={
  listErr,nonNumber,range,trunc:snap(trunc),zeroFill:snap(zeroFill),empty:snap(empty),
  copyIndep:snap(cat),catFirst:cat[0],catLast:cat[4],
  typedOffset:snap(tcat),typedOffset2:snap(tcat2),taAfter:snap(ta)
};
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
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
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
