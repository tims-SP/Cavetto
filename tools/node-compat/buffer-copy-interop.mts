// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-buffer-copy-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const Buffer=process.getBuiltinModule('buffer').Buffer;

function run(){
  const trace=[];
  function capture(source,target,a,b,c){
    try{
      const n=Buffer.prototype.copy.call(source,target,a,b,c);
      trace.push([n,Array.from(new Uint8Array(target.buffer,target.byteOffset,target.byteLength))]);
    }catch(e){
      trace.push([e.name,e.code,e.message]);
    }
  }
  const src=Buffer.from([1,2,3]);
  capture(src,Buffer.alloc(4));
  capture(src,Buffer.alloc(4),-1);
  const offsets=[-1,-3,-5,0,1,1.5,2.9,NaN,Infinity,-Infinity,null,undefined,"1","abc",{},Number.MAX_SAFE_INTEGER,true,3,4,10];
  for(const a of offsets){
    capture(src,Buffer.alloc(4),a);
    capture(src,Buffer.alloc(4),0,a);
    capture(src,Buffer.alloc(4),0,0,a);
  }
  for (const view of [new Int16Array([513,1027]),new Uint8ClampedArray(4),new DataView(new ArrayBuffer(4))]){
    capture(src,view);
    capture(view,Buffer.alloc(4));
    capture(view,Buffer.alloc(4),1,1);
  }
  capture(Uint8Array.from([4,5,6]),Buffer.alloc(4),0,0,3);
  capture(Buffer.from([4,5,6]),Uint8Array.from([9,9,9,9]),0,0,3);
  capture(new DataView(new ArrayBuffer(4)),Buffer.alloc(4),0,0,3);
  capture(Buffer.from([4,5,6]),new DataView(new ArrayBuffer(4)),0,0,3);
  capture(null,Buffer.alloc(4),0,0,3);
  capture(Buffer.from([4,5,6]),null,0,0,3);
  capture([4,5,6],Buffer.alloc(4),0,0,3);
  capture(Buffer.from([4,5,6]),[9,9,9,9],0,0,3);
  capture({},Buffer.alloc(4),0,0,3);
  capture(Buffer.from([4,5,6]),{},0,0,3);
  const base=Uint8Array.from([1,2,3,4,5,6,7,8]);
  capture(base.subarray(0,5),base.subarray(3,8),0,0,5);
  const base2=Uint8Array.from([1,2,3,4,5,6,7,8]);
  capture(base2.subarray(3,8),base2.subarray(0,5),0,0,5);
  const base3=Uint8Array.from([1,2,3,4,5,6,7,8]);
  capture(base3.subarray(0,5),base3.subarray(3,8),1,0,4);
  const base4=Uint8Array.from([1,2,3,4,5,6,7,8]);
  capture(base4.subarray(3,8),base4.subarray(0,5),2,0,5);
  return trace;
}
const payload=run();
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
  assert.deepEqual(ref[0],[3,[1,2,3,0]]);
  assert.equal(ref[1][1],"ERR_OUT_OF_RANGE");
  assert.equal(ref.length,85);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}

