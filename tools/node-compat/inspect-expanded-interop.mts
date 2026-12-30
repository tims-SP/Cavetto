// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-inspect-expanded-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const {inspect}=process.getBuiltinModule('util');
const {deepStrictEqual}=process.getBuiltinModule('assert');

const opts={compact:false,customInspect:false,colors:false,depth:20,sorted:true,breakLength:Infinity};

function run(){
  const state={};

  // nested plain objects
  state.nested={a:{b:{c:1}},d:{e:{f:2}},g:3};

  // sparse arrays
  const sparse=[1,,3];
  sparse[6]=7;
  state.sparse=sparse;

  // object keys and symbols
  const sym=Symbol("tag");
  const obj={b:2,a:1,c:3};
  obj[sym]="symval";
  state.keys=obj;

  // arrays with extra keys
  const arr=[1,2,3];
  arr.alpha="a";
  arr.beta={x:1};
  arr[sym]=42;
  state.arrKeys=arr;

  // deep arrays
  const deep=[1,[2,[3,[4,[5,[6,[7,[8]]]]]]]];
  state.deep=deep;

  // empty arrays
  state.empty=[];
  state.emptyNested={a:[],b:[[]],c:{d:[]}};

  // adjacent nested primitives
  state.primitives={x:1,y:"two",z:true,w:null,v:undefined,u:NaN,t:-0,b:1n};
  state.mixed=[1,"two",true,null,undefined,NaN,-0,1n,{a:1},[2]];

  // sorted keys
  state.sorted={z:1,a:2,m:3,B:4,b:5,0:6,2:7,1:8,[sym]:9};

  // extra: arrays with objects and symbols interleaved
  const arr2=[{a:1},[2],{b:2}];
  arr2.k="v";
  arr2[sym]=sym;
  state.arr2=arr2;

  const result={};
  for(const [k,v] of Object.entries(state)){
    result[k]=inspect(v,opts);
  }

  const map = new Map([["x",1],["y",2],["z",3]]);
  const set = new Set([3,2,1]);
  const loop = new Map();
  loop.set("self", loop);
  const getter = new Set([1]);
  Object.defineProperty(getter, "note", {enumerable:true,get(){throw Error("unexpected getter");}});
  const labelled = new Set([1]);
  Object.defineProperty(labelled, inspect.custom, {value(depth, options) {
    return "label(" + depth + "," + options.depth + ")";
  }});
  const self = new Map([["x",1]]);
  Object.defineProperty(self, inspect.custom, {value(){return this;}});
  const parent = new Set([new Map()]);
  Object.defineProperty([...parent][0], inspect.custom, {value(){return parent;}});
  const styled = new Set([1]);
  Object.defineProperty(styled, inspect.custom, {value(depth, options, formatter) {
    return options.stylize("mark(" + depth + "," + options.depth + "," + (formatter === inspect) + ")", "special");
  }});
  const redirect = new Map();
  Object.defineProperty(redirect, inspect.custom, {value(){return styled;}});
  const ancestor = new Set([new Map()]);
  const via = new Set();
  Object.defineProperty([...ancestor][0], inspect.custom, {value(){return via;}});
  Object.defineProperty(via, inspect.custom, {value(){return ancestor;}});
  const owner = new Map();
  owner.set("child", {[inspect.custom](){return owner;}});
  const nested = {[inspect.custom](depth, options){return depth + ":" + options.depth;}};
  const symbolCycle = {};
  symbolCycle[Symbol("back")] = symbolCycle;
  result.collections = [
    inspect(map), inspect(set), inspect(loop), inspect(getter),
    inspect(map,{maxArrayLength:1}), inspect(set,{maxArrayLength:0}),
    inspect(map,{maxArrayLength:null,compact:false}), inspect(set,{sorted:true,maxArrayLength:2}),
    inspect(new Set([map]),{depth:0}),
    process.getBuiltinModule("util").format("%s",new Set([labelled])),
    process.getBuiltinModule("util").format("%s",labelled),
    inspect(new Map([[labelled,self]]),{depth:null}),
    inspect(new Set([labelled]),{depth:0,customInspect:false}),
    inspect(parent),
    inspect(ancestor),
    inspect(owner, {depth:null}),
    inspect(new Set([nested]), {depth:3}),
    inspect({[inspect.custom](){return redirect;}}),
    process.getBuiltinModule("util").format("%s", {map, set}),
    process.getBuiltinModule("util").formatWithOptions({customInspect:false},"%s",symbolCycle),
    inspect(new Set([redirect]),{depth:0}),
    inspect(new Map([[1,styled]]),{colors:true,depth:null}),
    inspect(redirect,{stylize:(text,kind)=>kind+"<"+text+">"}),
    process.getBuiltinModule("util").format("%s",new Set([redirect])),
    process.getBuiltinModule("util").formatWithOptions({customInspect:false},"%s",new Set([styled])),
    process.getBuiltinModule("util").formatWithOptions({maxArrayLength:1},"%s",map),
  ];

  // deepStrictEqual comparisons to surface inspect output in error messages
  const a1=[1,2];
  a1.extra=1;
  const a2=[1,2];
  a2.extra=2;
  try{
    deepStrictEqual(a1,a2);
    result.arrExtraEqual="equal";
  }catch(e){
    result.arrExtraEqual="threw";
    result.arrExtraEqualMessage=e.message;
  }

  // symbols in arrays
  const s1=[1];
  const s2=[1];
  const k=Symbol("k");
  s1[k]=1;
  s2[k]=2;
  try{
    deepStrictEqual(s1,s2);
    result.arrSymEqual="equal";
  }catch(e){
    result.arrSymEqual="threw";
    result.arrSymEqualMessage=e.message;
  }

  // sparse arrays deepStrictEqual
  const sp1=[1,,3];
  const sp2=[1,undefined,3];
  try{
    deepStrictEqual(sp1,sp2);
    result.sparseVsUndefined="equal";
  }catch(e){
    result.sparseVsUndefined="threw";
    result.sparseVsUndefinedMessage=e.message;
  }

  return result;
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
  assert.equal(ref.arrExtraEqual,"threw");
  assert.equal(ref.arrSymEqual,"threw");
  assert.equal(ref.sparseVsUndefined,"threw");
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS"}));
}finally{rmSync(dir,{recursive:true,force:true})}
