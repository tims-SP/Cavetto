// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-assert-cycle-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const {partialDeepStrictEqual,deepStrictEqual,deepEqual }=process.getBuiltinModule('assert');
const {isDeepStrictEqual}=process.getBuiltinModule('util');

function capture(fn){
  try{ const value=fn(); return {status:"PASS",value}; }
  catch(err){ return {status:"FAIL",code:err.code}; }
}

const pairs=[];
{
  // two self cycles
  {
    const a={v:1};a.self=a;
    const b={v:1};b.self=b;
    pairs.push(["twoSelfCycles",a,b]);
  }
  // unequal nested offset cycles
  {
    const a={};a.a=a;
    const b={};b.a={a:a};
    pairs.push(["offsetCycles",a,b]);
  }
  // cross-root shared aliases
  {
    const shared={x:1};
    const a={p:shared,q:shared};
    const b={p:{x:1},q:{x:1}};
    pairs.push(["sharedAliases",a,b]);
  }
  // shared alias mirror
  {
    const sa={x:1},sb={x:1};
    const a={p:sa,q:sa};
    const b={p:sb,q:sb};
    pairs.push(["sharedAliasMirror",a,b]);
  }
  // self cycle through arrays
  {
    const a=[1,2];a.push(a);
    const b=[1,2];b.push(b);
    pairs.push(["arraySelfCycle",a,b]);
  }
  // self cycle through sets
  {
    const a=new Set([1]);a.add(a);
    const b=new Set([1]);b.add(b);
    pairs.push(["setSelfCycle",a,b]);
  }
  // partial subset
  {
    const a={x:1};
    const b={x:1,y:2};
    pairs.push(["partialSubset",a,b]);
  }
  // partial non-subset
  {
    const a={x:1,y:3};
    const b={x:1,y:2};
    pairs.push(["partialNonSubset",a,b]);
  }
  // cyclic partial subset
  {
    const a={x:1};a.self=a;
    const b={x:1,y:2};b.self=b;
    pairs.push(["cyclicPartialSubset",a,b]);
  }
}

pairs.push(["sparse",[,1, ,],[, ,1]],["holeVsUndefined",[1, ,],[1,undefined]],["omittedHole",[1,2],[,1]]);
pairs.push(["nan",NaN,NaN],["nestedNaN",[NaN],[NaN]],["nanString",NaN,"NaN"]);
const boxed = Object(Symbol());
const fake = Object.create(Symbol.prototype);
Object.defineProperty(fake,Symbol.toStringTag,{value:"Symbol"});
pairs.push(["boxedBool",Object(true),Object(false)],["boxedNum",Object(1),Object(2)],["symbol",boxed,Object(Symbol())],["fake",boxed,fake],["fakeReverse",fake,boxed]);
const key=Symbol();
const r=/a/g;
r.lastIndex=2;
pairs.push(["regexIndex",r,/a/g],["invalidDates",new Date(NaN),new Date(NaN)]);
for(const [name,a,b] of [["arrays",[1],[1]],["views",new Uint8Array(1),new Uint8Array(1)]]){
  a[key]=true;b[key]=false;pairs.push([name,a,b]);
}
const state={};
for(const [name,a,b] of pairs){
  state[name]={
    partialDeepStrictEqual:capture(()=>partialDeepStrictEqual(a,b)),
    deepStrictEqual:capture(()=>deepStrictEqual(a,b)),
    deepEqual:capture(()=>deepEqual(a,b)),
    isDeepStrictEqual:capture(()=>isDeepStrictEqual(a,b)),
  };
}

// reverse-direction partial subset check
{
  const b={x:1},a={x:1,y:2};
  state.partialSubsetReverse= capture(()=>partialDeepStrictEqual(a,b));
}

for(const [a,b] of [[1,true],[{x:1},{x:"1"}],[0,-0],[1,1]]) {
  try { process.getBuiltinModule("assert").notDeepEqual(a,b); } catch (err) { (state.looseMessages??=[]).push(err.message); }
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
  assert.equal(ref.partialSubset.partialDeepStrictEqual.status,"FAIL");
  assert.equal(ref.partialNonSubset.partialDeepStrictEqual.status,"FAIL");
  assert.equal(ref.twoSelfCycles.deepStrictEqual.status,"PASS");
  assert.equal(ref.offsetCycles.deepStrictEqual.status,"FAIL");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",pairs:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
