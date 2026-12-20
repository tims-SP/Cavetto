// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-tls-constructor-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const state={};
const tls=process.getBuiltinModule('tls');
const errShape=e=>({name:e?.name??null,code:e?.code??null});
const captureErr=f=>{try{const value=f();return {ok:true,value};}catch(e){return {ok:false,error:errShape(e)};}};
state.construct = captureErr(()=>{
  const s=new tls.TLSSocket(null,{ALPNProtocols:['h2','http/1.1']});
  const out={destroyed:s.destroyed,alpnProtocol:s.alpnProtocol===undefined?null:s.alpnProtocol};
  s.destroy();
  out.afterDestroy={destroyed:s.destroyed};
  return out;
});
state.constructNoOptions = captureErr(()=>{
  const s=new tls.TLSSocket(null);
  const out={destroyed:s.destroyed};
  s.destroy();
  return out;
});
state.invalidAlpnNonArray = captureErr(()=>{
  const s=new tls.TLSSocket(null,{ALPNProtocols:'h2'});
  s.destroy();
  return {destroyed:s.destroyed};
});
state.invalidAlpnEmpty = captureErr(()=>{
  const s=new tls.TLSSocket(null,{ALPNProtocols:[]});
  s.destroy();
  return {destroyed:s.destroyed};
});
state.invalidAlpnNonString = captureErr(()=>{
  const s=new tls.TLSSocket(null,{ALPNProtocols:[123]});
  s.destroy();
  return {destroyed:s.destroyed};
});
state.invalidAlpnNull = captureErr(()=>{
  const s=new tls.TLSSocket(null,{ALPNProtocols:null});
  s.destroy();
  return {destroyed:s.destroyed};
});
state.nextTickBeforeClose = captureErr(()=>{
  const s=new tls.TLSSocket(null,{ALPNProtocols:['http/1.1']});
  const out={immediateDestroyed:s.destroyed};
  out.order=["sync"];
  s.once("close",()=>{out.order.push("close");finish()});
  process.nextTick(()=>{out.order.push("tick");s.destroy();});
  out.afterNextTickSchedule={destroyed:s.destroyed};
  return out;
});
state.optionsUndefined = captureErr(()=>{
  const s=new tls.TLSSocket(null,undefined);
  s.destroy();
  return {destroyed:s.destroyed};
});
state.optionsNonObject = captureErr(()=>{
  const s=new tls.TLSSocket(null,1);
  s.destroy();
  return {destroyed:s.destroyed};
});
state.readableWritable = captureErr(()=>{
  const s=new tls.TLSSocket(null,{ALPNProtocols:['http/1.1']});
  const out={readable:typeof s.on==='function'&&typeof s.read==='function',writable:typeof s.write==='function'};
  s.destroy();
  out.destroyed=s.destroyed;
  return out;
});
state.destroyIdempotent = captureErr(()=>{
  const s=new tls.TLSSocket(null,{ALPNProtocols:['http/1.1']});
  if(typeof s.destroy==='function'){s.destroy();s.destroy();}
  return {destroyed:s.destroyed};
});
function finish(){
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);
}`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(ref.nextTickBeforeClose.value.order,["sync","tick","close"]);
  assert.equal(ref.construct.ok,true);
  assert.equal(ref.construct.value.destroyed,false);
  assert.equal(ref.invalidAlpnNonArray.ok,false);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
