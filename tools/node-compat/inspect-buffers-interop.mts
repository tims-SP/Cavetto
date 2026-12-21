// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-inspect-buffers-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
function run(){
  const pairs=[];const util=process.getBuiltinModule("util");
  const rec=(label,fn)=>pairs.push([label,fn()]);
  rec("format.sab.empty",()=>util.format(new SharedArrayBuffer(0)));
  rec("format.sab.4",()=>util.format(new SharedArrayBuffer(4)));
  rec("format.ab.empty",()=>util.format(new ArrayBuffer(0)));
  rec("format.ab.4",()=>util.format(new ArrayBuffer(4)));
  rec("format.ab.bytes",()=>{const b=new ArrayBuffer(8);new Uint8Array(b).set([1,2,3,255,16,0,7,8]);return util.format(b);});
  rec("format.sab.bytes",()=>{const b=new SharedArrayBuffer(8);new Uint8Array(b).set([1,2,3,255,16,0,7,8]);return util.format(b);});
  rec("inspect.ab",()=>util.inspect(new ArrayBuffer(4)));
  rec("inspect.sab",()=>util.inspect(new SharedArrayBuffer(4)));
  rec("inspect.ab.detached",()=>{const b=new ArrayBuffer(4);b.transfer(0);return util.inspect(b);});
  rec("format.ab.detached",()=>{const b=new ArrayBuffer(4);b.transfer(0);return util.format(b);});
  rec("format.ab.custom",()=>{const b=new ArrayBuffer(4);b.foo=1;return util.format(b);});
  rec("format.sab.custom",()=>{const b=new SharedArrayBuffer(4);b.foo=1;return util.format(b);});
  rec("colors.symbol",()=>util.formatWithOptions({colors:true},Symbol()));
  rec("colors.symbol.foo",()=>util.formatWithOptions({colors:true},Symbol("foo")));
  for (const K of [ArrayBuffer,SharedArrayBuffer]){
    for (const size of [0,4,101]){
      const value=new K(size);
      if(size)new Uint8Array(value)[0]=241;
      for(const options of [{},{colors:true},{maxArrayLength:3},{maxArrayLength:0},{showHidden:true},{showHidden:true,colors:true},{compact:false},{depth:-1}]){
        pairs.push([K.name,size,options,util.inspect(value,options)]);
      }
    }
  }
  for(const K of [ArrayBuffer,SharedArrayBuffer]){
    const b=new K(4);
    Object.defineProperty(b,"hidden",{value:4});
    pairs.push([K.name,"hidden",util.inspect(b,{showHidden:true,colors:true})]);
    try {util.inspect(b,{maxArrayLength:-1});}
    catch(e){pairs.push([K.name,"range",e.code,e.name,e.message]);}
  }
  let getterCalls=0;const getterAb=new ArrayBuffer(4);Object.defineProperty(getterAb,"g",{enumerable:true,get(){getterCalls++;return 9;}});
  rec("ab.accessor.inspect",()=>util.inspect(getterAb));
  rec("ab.accessor.showHidden",()=>util.inspect(getterAb,{showHidden:true}));
  rec("ab.accessor.getterCalls",()=>getterCalls);
  const nestedGetter=new ArrayBuffer(4);const holder={inner:nestedGetter};Object.defineProperty(nestedGetter,"ng",{enumerable:true,get(){getterCalls++;return 3;}});
  rec("ab.nested",()=>util.inspect(holder));
  rec("ab.nested.getterCalls",()=>getterCalls);
  let speciesCalls=0;const speciesAb=new ArrayBuffer(4);Object.defineProperty(speciesAb,Symbol.species,{configurable:true,get(){speciesCalls++;return null;}});
  rec("ab.species.inspect",()=>util.inspect(speciesAb));
  rec("ab.species.calls",()=>speciesCalls);
  rec("species.calls.final",()=>speciesCalls);
  rec("accessor.getters.true",()=>util.inspect(getterAb,{getters:true}));
  rec("accessor.calls.final",()=>getterCalls);
  return pairs;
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
  assert.equal(ref.length,76);
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
