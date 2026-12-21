// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-deprecate-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const payload={};
const u=process.getBuiltinModule("util");
const err=e=>[typeof e?.name==="string"?e.name:null,typeof e?.code==="string"?e.code:null,
  typeof e?.message==="string"?e.message:null];
const warnings=[];
process.on("warning",w=>warnings.push({
  name:typeof w?.name==="string"?w.name:null,
  code:typeof w?.code==="string"?w.code:null,
  message:String(w?.message??""),
}));

payload.privateExport=Object.hasOwn(u,"pendingDeprecate");
payload.shape=[typeof u.deprecate,u.deprecate.length,u.deprecate.name];
payload.invalid=[
  ()=>u.deprecate(()=>{},"m",1),
  ()=>u.deprecate(()=>{},"m",true),
  ()=>u.deprecate(()=>{},"m",false),
  ()=>u.deprecate(()=>{},"m",null),
  ()=>u.deprecate(()=>{},"m",{}),
].map(fn=>{try{fn();return "no-throw";}catch(e){return err(e);}});
payload.codeUndefined=[u.deprecate(()=>{},"m",undefined) instanceof Function,
  u.deprecate(()=>{},"m") instanceof Function];

const lengths=[];
for(const fn of [function(){},function(a){},function(a,b,c){},function(...a){},
  function(a,b,c,...d){},()=>{},(a)=>{},(a,b,c)=>{},(...a)=>{},(a,b,c,...d)=>{}]){
  const d=u.deprecate(fn);
  lengths.push([fn.length,d.length,JSON.stringify(Object.getOwnPropertyDescriptor(d,"length"))]);
}
payload.lengths=lengths;

function Original(){
  this.arg=arguments[0];
}
Original.prototype.method=function(){return this.arg*2;};
Original.staticValue=7;
let called=0;
const wrap=u.deprecate(function(a,b){called++;return [this&&this.tag,a+b];},"plain");
payload.call=[wrap.call({tag:"ctx"},2,3),called];
payload.named=[wrap.name,Object.getOwnPropertyDescriptor(wrap,"name"),
  ...Object.keys(Object.getOwnPropertyDescriptor(wrap,"name")).sort()];
payload.noPrototype=[Object.getPrototypeOf(wrap)===Function.prototype,
  wrap.prototype!==undefined,Object.getOwnPropertyDescriptor(wrap,"prototype")];
const withProto=u.deprecate(Original,"proto");
payload.prototype=[withProto.prototype===Original.prototype,
  Object.getPrototypeOf(withProto)===Original,
  withProto.prototype.method,withProto.staticValue,
  Object.getOwnPropertyDescriptor(withProto,"prototype")];
const instance=new withProto(5);
payload.construct=[instance.arg,instance instanceof withProto,instance instanceof Original,
  instance.method(),Object.getPrototypeOf(instance)===Original.prototype];
class Derived extends withProto{
  get value(){return this.arg+1;}
}
const derived=new Derived(9);
payload.extend=[derived.arg,derived.value,derived instanceof Derived,derived instanceof Original];
const plain=u.deprecate(Original,"plain",undefined,{modifyPrototype:false});
const plainInstance=new plain(3);
payload.modifyOff=[Object.getPrototypeOf(plain)===Function.prototype,
  plain.prototype!==Original.prototype,plain.prototype.method,
  plainInstance instanceof plain,plainInstance instanceof Original,plainInstance.arg,
  Object.getOwnPropertyDescriptor(plain,"prototype")];

const once=u.deprecate(()=>1,"once");
payload.onceValue=[once(),once()];
const two1=u.deprecate(()=>2,"twice");
const two2=u.deprecate(()=>3,"twice");
payload.twiceValue=[two1(),two2(),two1()];
const code1=u.deprecate(()=>4,"coded","deprecatesque");
const code2=u.deprecate(()=>5,"coded","deprecatesque");
payload.codeValue=[code1(),code2(),code1(),code2()];
const exp1=u.deprecate(()=>6,"exp1","ExperimentalWarning");
const exp2=u.deprecate(()=>7,"exp2","ExperimentalWarning");
payload.expValue=[exp1(),exp1(),exp2()];
process.noDeprecation=false;

payload.final=[payload.shape,payload.invalid,payload.codeUndefined,payload.call,payload.named,
  payload.prototype,payload.construct,payload.extend,payload.modifyOff,payload.onceValue,
  payload.twiceValue,payload.codeValue,payload.expValue];
setTimeout(()=>{
  payload.warnings=warnings.map(w=>[w.name,w.code,w.message]);
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],
      ["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
},50);
`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,2000));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),
    [join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(ref.shape,["function",3,"deprecate"]);
  assert.deepEqual(ref.invalid.map((e:unknown[])=>e[1]),
    ["ERR_INVALID_ARG_TYPE","ERR_INVALID_ARG_TYPE","ERR_INVALID_ARG_TYPE","ERR_INVALID_ARG_TYPE","ERR_INVALID_ARG_TYPE"]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",warnings:actual.warnings.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
