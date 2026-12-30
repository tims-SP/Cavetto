// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-inspect-typed-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const {inspect}=process.getBuiltinModule('util');
const {strictEqual,deepStrictEqual}=process.getBuiltinModule('assert');

const opts={compact:false,customInspect:false,sorted:true,breakLength:Infinity,maxArrayLength:Infinity,getters:true};

function run(){
  const state={};

  // Buffer
  const buf=Buffer.from([1,2,3,255]);
  state.buffer=inspect(buf,opts);

  state.compactBytes=[0,1,2,6,7,10,26,100,101,120].map(n=>
    inspect(Uint8Array.from({length:n},(_,i)=>(i*89)%256)));

  // Uint8Array
  state.u8=inspect(new Uint8Array([1,2,3,255]),opts);

  // Uint16Array
  state.u16=inspect(new Uint16Array([1,2,65535]),opts);
  const shadowed=new Uint16Array([4,8]);
  Object.defineProperties(shadowed,{
    length:{value:1},
    byteLength:{get(){throw Error("inspect read shadowed byteLength");}}
  });
  state.shadowed=inspect(shadowed,opts);
  const oldSpecies=Object.getOwnPropertyDescriptor(Uint8Array,Symbol.species);
  try{
    Object.defineProperty(Uint8Array,Symbol.species,{configurable:true,get(){throw Error("species");}});
    state.species=inspect(new Uint8Array([1,2]));
  }finally{
    if(oldSpecies)Object.defineProperty(Uint8Array,Symbol.species,oldSpecies);
    else delete Uint8Array[Symbol.species];
  }
  const pair={get tag(){return "pair";}};
  const child={get tag(){return "child";},parent:pair};
  Object.defineProperty(child,inspect.custom,{value(){throw Error("disabled hook");}});
  pair.child=child;
  state.disabledHook=inspect(pair,{customInspect:false,getters:true,depth:null,breakLength:Infinity});

  // Int16Array
  state.i16=inspect(new Int16Array([-1,0,32767]),opts);

  // BigInt64Array
  state.bi64=inspect(new BigInt64Array([1n,-2n,9007199254740993n]),opts);

  // empty typed arrays
  state.emptyU8=inspect(new Uint8Array(0),opts);
  state.emptyBuf=inspect(Buffer.alloc(0),opts);

  // extra property
  const t=new Uint8Array([1,2,3]);
  t.extra="prop";
  state.extraProp=inspect(t,opts);

  // symbol
  const sym=Symbol("tag");
  t[sym]=42;
  state.symbolProp=inspect(t,opts);

  // signed zero
  state.signedZero=inspect(new Float64Array([-0,0,1]),opts);

  // maxArrayLength 1
  state.maxArrayLen1=inspect(new Uint8Array([1,2,3,4]),{...opts,maxArrayLength:1});

  // Buffer vs Uint8Array same bytes: upstream assert.deepStrictEqual behavior
  const b=Buffer.from([1,2,3]);
  const u=new Uint8Array([1,2,3]);
  try{
    deepStrictEqual(b,u);
    state.bufVsU8="equal";
  }catch(e){
    state.bufVsU8="threw";
    state.bufVsU8Message=e.message;
  }

  // extra property deepStrictEqual messages
  const a1=new Uint8Array([1,2]);
  a1.extra=1;
  const a2=new Uint8Array([1,2]);
  a2.extra=2;
  try{
    deepStrictEqual(a1,a2);
    state.extraPropEqual="equal";
  }catch(e){
    state.extraPropEqual="threw";
    state.extraPropEqualMessage=e.message;
  }

  // own symbol properties deepStrictEqual
  const s1=new Uint8Array([1]);
  const s2=new Uint8Array([1]);
  const k=Symbol("k");
  s1[k]=1;
  s2[k]=2;
  try{
    deepStrictEqual(s1,s2);
    state.symbolEqual="equal";
  }catch(e){
    state.symbolEqual="threw";
    state.symbolEqualMessage=e.message;
  }

  const {partialDeepStrictEqual,deepEqual}=process.getBuiltinModule("assert");
  state.partial=[];
  for(const create of [xs=>Uint8Array.from(xs),xs=>Uint8Array.from(xs).buffer,
      xs=>{const v=new Uint8Array(new SharedArrayBuffer(xs.length));v.set(xs);return v.buffer;}]){
    for(const expected of [[1,3],[2],[3,1],[1,2],[2,3]]){
      try{partialDeepStrictEqual(create([1,2,3]),create(expected));state.partial.push(true);}
      catch(e){state.partial.push(e.code);}
    }
  }
  for(const C of [Map,Set]){
    const a=new C(),b=new C();
    a.x=5;
    partialDeepStrictEqual(a,b);
    try{partialDeepStrictEqual(b,a);state.partial.push(true);}
    catch(e){state.partial.push(e.code);}
  }
  deepEqual(new Float16Array([-0]),new Float16Array([0]));
  class Calendar extends Date {constructor(){super(1234);this[0]="day";}}
  class Pattern extends RegExp {constructor(){super("abc","gi");this[0]="word";}}
  state.special=[new Calendar(),new Pattern(),new Set([2,1]),new Map([[2,3],[1,"1"]]),new Date(NaN)].map(x=>inspect(x,opts));
  return state;
}

const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(run())});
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
  assert.equal(ref.bufVsU8,"threw");
  assert.equal(ref.extraPropEqual,"threw");
  assert.equal(ref.symbolEqual,"threw");
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS"}));
}finally{rmSync(dir,{recursive:true,force:true})}
