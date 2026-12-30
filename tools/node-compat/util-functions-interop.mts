// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-util-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const payload={};
const u=process.getBuiltinModule("util");
{
  const mime = u.MIMEType.parse("Text/HTML;Charset=UTF-8");
  const params = mime.params;
  const token = Symbol("arg");
  const errors = [
    () => new u.MIMEType(token), () => u.MIMEType.parse(token), () => {mime.type=token;},
    () => {mime.subtype=token;}, () => params.set(token,"x"), () => params.set("x",token),
    () => params.has(token), () => params.get(token), () => params.delete(token),
    () => new u.MIMEType("text/plain", 1),
    () => new u.MIMEType("  te xt/html"), () => new u.MIMEType("text/bad type"),
    () => {mime.type="bad/type";}, () => {mime.subtype="";},
    () => params.set("Bad Name","x"), () => params.set("a","a\nb"),
  ].map(run=>{
    try { run(); return null; }
    catch (err) { return [err.name,err.code,err.code ? String(err) : null]; }
  });
  params.set("FoO","two words");
  const before = [params.has("foo"),params.get("FOO"),String(mime)];
  params.delete("Foo");
  payload.mime = {errors,before,after:[...params],invalid:u.MIMEType.parse("bad type"),
    identity:[params.entries===params[Symbol.iterator],params.toJSON===params.toString,mime.toJSON===mime.toString]};
}
function fn(a,b){}
function child(){}
u.inherits(child,fn);
const d=Object.getOwnPropertyDescriptor(child,"super_");
payload.inherits={
  descriptor:{writable:d.writable,enumerable:d.enumerable,configurable:d.configurable,hasValue:typeof d.value},
  proto:Object.getPrototypeOf(child.prototype)===fn.prototype,
  ctor:child.super_===fn,
  thisValue:child.super_.call(null)===undefined,
  notFn:(()=>{try{u.inherits(child,null);return "no-throw";}catch(e){return e.code;}})(),
  notCtor:(()=>{try{u.inherits(null,fn);return "no-throw";}catch(e){return e.code;}})(),
  badSuper:(()=>{try{u.inherits(child,()=>{});return "no-throw";}catch(e){return e.code;}})(),
  str:(()=>{try{u.inherits(child,"x");return "no-throw";}catch(e){return e.code;}})()
};
const order=[];
payload.order=order;
payload.names=[u.inherits.name,u.callbackify.name];
payload.invalid=[()=>u.callbackify(null),()=>u.callbackify(async()=>1)(1)].map(run=>{
  try {run();return "no-throw";} catch(e) {return [e.name,e.code,e.message];}
});
function fail(){throw Error("sync");}
try {u.callbackify(fail)(()=>order.push("unexpected"));} catch(e){payload.sync=e.message;}
async function ok(x){return this.tag+x;}
const sym=Symbol("metadata");
Object.defineProperty(ok,sym,{value:42});
const cb=u.callbackify(ok);
payload.meta=[cb.name,cb.length,cb[sym]];
const receiver={tag:"ctx"};
let pending=2;
cb.call(receiver,1,function(err,value){
  payload.success=[this===receiver,err,value,arguments.length];
  order.push("success");
  if(!--pending)done();
});
u.callbackify(()=>Promise.reject(null))(function(err){
  payload.rejection=[err.name,err.code,err.reason,err.message,arguments.length];
  order.push("reject");
  if(!--pending)done();
});
order.push("sync");
Promise.resolve().then(()=>order.push("promise"));
function done(){
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else{
  console.log("result="+answer);
}}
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
  assert.deepEqual(ref.order,["sync","promise","success","reject"]);
  assert.equal(ref.sync,"sync");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",order:ref.order}));
}finally{rmSync(dir,{recursive:true,force:true})}
