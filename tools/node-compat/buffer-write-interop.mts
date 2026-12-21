// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-write-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const Buffer=process.getBuiltinModule('buffer').Buffer;

function errInfo(err){
  return {isRange:err instanceof RangeError,isType:err instanceof TypeError,name:err&&err.name,code:err&&err.code,message:err&&err.message};
}
function runCase(fn,args){
  const backing=Buffer.alloc(20,0xaa);
  const buf=backing.subarray(2,18);
  const snap=Buffer.from(buf);
  try{
    const ret=fn.apply(buf,args);
    return {ok:true,ret:ret===undefined?null:ret,bytes:backing.toString('hex'),mutated:!snap.equals(buf)};
  }catch(err){
    return {ok:false,err:errInfo(err),bytes:backing.toString('hex'),mutated:!snap.equals(buf)};
  }
}
function run(){
  const rows=[];
  const fixed=["writeUInt8","writeUint8","writeUInt16BE","writeUInt16LE","writeUInt32BE","writeUInt32LE","writeInt8","writeInt16BE","writeInt16LE","writeInt32BE","writeInt32LE","writeFloatBE","writeFloatLE","writeDoubleBE","writeDoubleLE","writeBigUInt64BE","writeBigUInt64LE","writeBigUint64LE","writeBigInt64BE","writeBigInt64LE"];
  const variable=["writeUIntLE","writeUIntBE","writeUintLE","writeUintBE","writeIntLE","writeIntBE"];
  const names=[...fixed,...variable];
  for(const name of names){
    const fn=Buffer.prototype[name];
    rows.push([name,"name",fn.name]);
    rows.push([name,"length",fn.length]);
  }
  for(const name of ["writeUint8","writeUint16LE","writeUint16BE","writeUint32LE","writeUint32BE","writeUintLE","writeUintBE","writeBigUint64LE","writeBigUint64BE"]){
    const alias=Buffer.prototype[name];
    const canonical=Buffer.prototype[name.replace(/Uint/,"UInt")];
    rows.push([name,"alias",alias===canonical,""]);
  }
  const offsets=[undefined,null,"",{},[],()=>{},true,false,NaN,1.01,-1,-0,Infinity,-Infinity,10,16,1.5,"x",1e21];
  const nums=[-1.5,undefined,null,"",{},[],()=>{},true,false,NaN,1.01,-1,-0,Infinity,-Infinity,255,256,-128,128,1.5,"x",2**33,-(2**40),1e21];
  const bigs=[0,-1,1e30,Object(3n),-4294967296n,-4294967297n,-1n << 64n,1n << 64n,-1n,0n,1n,0xffn,0xffffffffffffffffn,0x8000000000000000n,0x7fffffffffffffffn];
  for(const name of fixed){
    const fn=Buffer.prototype[name],isBig=name.includes("Big");
    const vals=isBig?bigs:nums;
    for(let i=0;i<offsets.length;i++)rows.push([name,"off"+i,runCase(fn,[isBig?1n:1,offsets[i]]),"",String(offsets[i]),serialize(offsets[i])]);
    for(let j=0;j<vals.length;j++)rows.push([name,"val"+j,runCase(fn,[vals[j],0]),"",String(vals[j]),serialize(vals[j])]);
  }
  const widths=[undefined,null,"",{},NaN,1.01,-1,0,1,2,3,4,5,6,7,1.5,"x",1n,4294967296];
  for(const name of variable){
    const fn=Buffer.prototype[name],isBig=name.includes("Big");
    for(let i=0;i<widths.length;i++)rows.push([name,"len"+i,runCase(fn,[isBig?1n:1,0,widths[i]]),"",String(widths[i]),serialize(widths[i])]);
    for(let i=0;i<offsets.length;i++)rows.push([name,"off"+i,runCase(fn,[isBig?1n:1,offsets[i],1]),"",String(offsets[i]),serialize(offsets[i])]);
    for(let width=1;width<=6;width++){
      for(const val of [-1,0,2**(8*width)-1,2**(8*width)]) rows.push([name,width,val,runCase(fn,[val,1,width])]);
    }
    const vals=isBig?bigs:nums;
    for(let j=0;j<vals.length;j++)rows.push([name,"val"+j,runCase(fn,[vals[j],0,1]),"",String(vals[j]),serialize(vals[j])]);
  }
  return rows;
}
function serialize(v){
  if(typeof v==="bigint")return v.toString()+"n";
  if(Object.is(v,-0))return "-0";
  if(typeof v==="number"&&Number.isNaN(v))return "NaN";
  if(typeof v!=="object"||v===null)return String(v);
  return Array.isArray(v)?"array":typeof v;
}
const payload=run();
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else{console.log("result="+answer);}`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload) as unknown[][];
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.equal(actual.length,ref.length,"row count");
  for(let i=0;i<ref.length;i++)assert.deepEqual(actual[i],ref[i],"row "+i+" "+ref[i]![0]+"/"+ref[i]![1]);
  console.log(JSON.stringify({status:"PASS",rows:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
