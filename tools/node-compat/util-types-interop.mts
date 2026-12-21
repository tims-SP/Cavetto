// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-util-types-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
{
  const t=process.getBuiltinModule("util/types");
  const trace=[["shared",t===process.getBuiltinModule("util").types]];
  const mapIt=new Map([[1,2]]).entries();
  const setIt=new Set([1]).values();
  const table={
    Date:new Date(0),
    RegExp:/x/,ArgumentsObject:(function(){return arguments})(),
    NativeError:new Error("x"),
    Map:new Map([[1,2]]),
    Set:new Set([1]),
    WeakMap:new WeakMap([[{},2]]),
    WeakSet:new WeakSet([{}]),
    Promise:Promise.resolve(1),
    MapIterator:mapIt, SetIterator:setIt,ArrayBuffer:new ArrayBuffer(1),
    DataView:new DataView(new ArrayBuffer(1)),
    TypedArray:new Uint8Array(1),
    AnyArrayBuffer:new ArrayBuffer(1),
    ArrayBufferView:new Uint8Array(1),
    Int8Array:new Int8Array(1),
    BigUint64Array:new BigUint64Array(1),
    Uint8Array:new Uint8Array(1),
    Uint8ClampedArray:new Uint8ClampedArray(1), Int16Array:new Int16Array(1),
    Uint16Array:new Uint16Array(1), Uint32Array:new Uint32Array(1), Int32Array:new Int32Array(1),
    Float32Array:new Float32Array(1), Float64Array:new Float64Array(1), BigInt64Array:new BigInt64Array(1),
  };
  for(const [suffix,real] of Object.entries(table)){
    const tag=Object.prototype.toString.call(real).slice(8,-1);
    const name="is"+suffix;
    const check=(label,value)=>trace.push([name,label,t[name](value)]);
    check("genuine",real);
    Object.defineProperty(real,Symbol.toStringTag,{value:"Unrelated",configurable:true});
    check("own tag",real);
    check("tag spoof",{[Symbol.toStringTag]:tag});
    check("throwing tag",{get [Symbol.toStringTag](){throw Error("tag read")}});
    check("null",null);
    check("prototype",Object.create(Object.getPrototypeOf(real)));
    check("proxy",new Proxy(real,{}));
    const {proxy,revoke}=Proxy.revocable(real,{});
    revoke();
    check("revoked",proxy);
  }
  const proxyCases = [
    ["plain", {}],
    ["forged-module", Object.defineProperty({}, Symbol.toStringTag, { value: "Module" })],
    ["proxy-throwing", new Proxy({}, { get() { throw new Error("get"); }, getPrototypeOf() { throw new Error("proto"); } })],
    ["proxy-function", new Proxy(function () {}, {})],
    ["nested-proxy",new Proxy(new Proxy({},{}),{})],
  ];
  for (const [label,value] of proxyCases) {
    trace.push([label, t.isProxy(value), t.isModuleNamespaceObject(value)]);
  }
  const revoked = Proxy.revocable({}, { get() { throw new Error("revoked"); } });
  revoked.revoke();
  trace.push(["revoked-proxy", t.isProxy(revoked.proxy), t.isModuleNamespaceObject(revoked.proxy)]);
  trace.push(["iterators",mapIt.next().value,setIt.next().value]);
  trace.push(["thenable",t.isPromise({then(){},catch(){}})]);
  trace.push(["private",typeof globalThis.__cavettoBuiltinClass]);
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
  assert.deepEqual(ref[0],["shared",true]);
  assert.deepEqual(ref.slice(-9,-3),[
    ["plain",false,false],["forged-module",false,false],["proxy-throwing",true,false],
    ["proxy-function",true,false],["nested-proxy",true,false],["revoked-proxy",true,false],
  ]);
  assert.deepEqual(ref.slice(-3),[["iterators",[1,2],1],["thenable",false],["private","undefined"]]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
