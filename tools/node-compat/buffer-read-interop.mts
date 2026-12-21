// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-buffer-read-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const Buffer=process.getBuiltinModule('buffer').Buffer;

function errInfo(err){
  return {
    isRange:err instanceof RangeError,
    isType:err instanceof TypeError,
    name:err&&err.name,
    code:err&&err.code,
    message:err&&err.message,
  };
}
function capture(fn){
  try{
    const value=fn();
    return {ok:true,value:typeof value==="bigint"?value.toString()+"n":Object.is(value,-0)?("-0"):String(value),kind:typeof value};
  }catch(err){
    return {ok:false,error:errInfo(err)};
  }
}
function run(){
  const state={};
  state.sizes=[-1, -0.5, NaN, Infinity, -Infinity, 0, 1.5].map(size=>
    [n=>Buffer(n),n=>new Buffer(n),Buffer.alloc,Buffer.allocUnsafe,Buffer.allocUnsafeSlow]
      .map(make=>capture(()=>make(size).length)));
  state.legacy=capture(()=>new Buffer(42,'utf8'));
  const data=Buffer.from([0x01,0x02,0x03,0x04,0x05,0x06,0x07,0x08,0x09,0x0a]);
  const input=[Object.assign(Object.create(null),{x:1}),undefined,'','0',null,{},[],()=>{},true,false,NaN,1.01,-1,Infinity,-Infinity,-4294967295,10,4294967296,'x',1.5,2**33,-(2**40),1e21,-0];
  const weird=[Symbol('s'),1n,new Number(1),Object.create(null)];
  const fixed=['readUInt8','readUint8','readUInt16BE','readUInt16LE','readUInt32BE','readUInt32LE','readInt8','readInt16BE','readInt16LE','readInt32BE','readInt32LE','readFloatBE','readFloatLE','readDoubleBE','readDoubleLE','readBigUInt64BE','readBigUInt64LE','readBigUint64LE','readBigInt64BE','readBigInt64LE'];
  state.fixed={};
  for(const fn of fixed){
    state.fixed[fn]=[...input,...weird].map(v=>capture(()=>data[fn](v).toString?.() ?? data[fn](v)));
  }
  state.variable={};
  for(const fn of ['readUIntLE','readUIntBE','readUintLE','readUintBE','readIntLE','readIntBE']){
    const rows=[];
    for(const offset of [undefined,'',null,{},[],()=>{},true,false,NaN,1.01,-1,Infinity,-Infinity,-4294967295,10,4294967296,'x',1.5,0,5,...weird]){
      for(const len of [undefined,'0',null,{},NaN,1.01,-1,Infinity,0,1,6,7,4294967296,1n,Symbol('l'),1.5]){
        rows.push([typeof offset,typeof len,capture(()=>data[fn](offset,len))]);
      }
    }
    state.variable[fn]=rows;
  }
  state.edge={
    empty:capture(()=>Buffer.alloc(0).readUInt8(0)),
    short:capture(()=>Buffer.alloc(1).readUInt16BE(0)),
    floatEnd:capture(()=>Buffer.alloc(1).readFloatLE(1)),
    bigEnd:capture(()=>Buffer.alloc(7).readBigUInt64LE(0)),
    negZero:capture(()=>data.readUInt8(-0)),
    negZeroFloat:capture(()=>data.readFloatLE(-0)),
    offsetDefault:capture(()=>data.readUInt8()),
    aliasEq:Buffer.prototype.readUInt8===Buffer.prototype.readUint8&&Buffer.prototype.readUInt16LE===Buffer.prototype.readUint16LE&&Buffer.prototype.readUInt32BE===Buffer.prototype.readUint32BE&&Buffer.prototype.readUIntLE===Buffer.prototype.readUintLE&&Buffer.prototype.readUIntBE===Buffer.prototype.readUintBE&&Buffer.prototype.readBigUInt64LE===Buffer.prototype.readBigUint64LE,
    aliasName:Buffer.prototype.readUint16LE.name,
    aliasLength:Buffer.prototype.readUint8.length,
    floatName:Buffer.prototype.readFloatLE.name,
    floatLength:Buffer.prototype.readFloatLE.length,
    pair:Buffer.prototype.readDoubleLE.name+"|"+Buffer.prototype.readDoubleLE.length,
  };
  state.values=[0,1,2,3,4,5,6,7,8,9].map(offset=>[
    capture(()=>data.readUInt8(offset)),
    capture(()=>data.readInt16BE(offset)),
    capture(()=>data.readUInt32LE(offset)),
    capture(()=>data.readFloatLE(offset)),
    capture(()=>data.readDoubleBE(offset)),
    capture(()=>data.readBigInt64LE(offset)),
  ]);
  state.aliases=['readUint8','readUint16LE','readUint16BE','readUint32LE','readUint32BE','readUintLE','readUintBE','readBigUint64LE','readBigUint64BE'].map(n=>[n,Buffer.prototype[n]===Buffer.prototype[n.replace('Uint','UInt')]]);
  return state;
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
  assert.equal(ref.edge.aliasEq,true);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",edge:Object.keys(ref.fixed).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
