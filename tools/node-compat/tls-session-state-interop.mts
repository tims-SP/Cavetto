// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-tls-session-state-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const state={};
const tls=process.getBuiltinModule('tls');
const errShape=e=>({name:e?.name??null,code:e?.code??null});
const captureErr=f=>{try{const value=f();return {ok:true,value};}catch(e){return {ok:false,error:errShape(e)};}};
const describe=v=>{
  if(v===null)return {kind:'null'};
  if(v===undefined)return {kind:'undefined'};
  if(typeof v==='string')return {kind:'string',length:v.length};
  if(Buffer.isBuffer(v))return {kind:'buffer',length:v.length};
  if(ArrayBuffer.isView(v))return {kind:'view',ctr:v.constructor?.name??null,byteLength:v.byteLength};
  if(v instanceof ArrayBuffer)return {kind:'arraybuffer',byteLength:v.byteLength};
  return {kind:typeof v};
};
state.beforeDestroy={
  getSession:captureErr(()=>{
    const s=new tls.TLSSocket(null);
    const out=describe(s.getSession());
    s.destroy();
    return out;
  }),
};
state.setSessionBefore={
  null:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(null));s.destroy();return r;}),
  undefined:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(undefined));s.destroy();return r;}),
  string:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession('abc'));s.destroy();return r;}),
  emptyString:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(''));s.destroy();return r;}),
  number:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(123));s.destroy();return r;}),
  object:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession({}));s.destroy();return r;}),
  bool:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(true));s.destroy();return r;}),
  buffer:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(Buffer.from([1,2,3])));s.destroy();return r;}),
  emptyBuffer:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(Buffer.alloc(0)));s.destroy();return r;}),
  uint8:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(new Uint8Array([1,2,3])));s.destroy();return r;}),
  uint8Empty:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(new Uint8Array(0)));s.destroy();return r;}),
  int8:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(new Int8Array([1,2,3])));s.destroy();return r;}),
  uint16:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(new Uint16Array([1,2,3])));s.destroy();return r;}),
  dataView:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(new DataView(new ArrayBuffer(4))));s.destroy();return r;}),
  arrayBuffer:captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession(new ArrayBuffer(4)));s.destroy();return r;}),
};
state.setSessionNoArgs=captureErr(()=>{const s=new tls.TLSSocket(null);const r=describe(s.setSession());s.destroy();return r;});
state.afterDestroy={
  getSession:captureErr(()=>{const s=new tls.TLSSocket(null);s.destroy();return describe(s.getSession());}),
  setSessionBuffer:captureErr(()=>{const s=new tls.TLSSocket(null);s.destroy();return describe(s.setSession(Buffer.from([1,2,3])));}),
  setSessionNull:captureErr(()=>{const s=new tls.TLSSocket(null);s.destroy();return describe(s.setSession(null));}),
  setSessionUndefined:captureErr(()=>{const s=new tls.TLSSocket(null);s.destroy();return describe(s.setSession(undefined));}),
  setSessionString:captureErr(()=>{const s=new tls.TLSSocket(null);s.destroy();return describe(s.setSession('abc'));}),
  setSessionUint8:captureErr(()=>{const s=new tls.TLSSocket(null);s.destroy();return describe(s.setSession(new Uint8Array([1,2])));}),
  setSessionDataView:captureErr(()=>{const s=new tls.TLSSocket(null);s.destroy();return describe(s.setSession(new DataView(new ArrayBuffer(2))));}),
};
state.types={
  getSession:captureErr(()=>{const s=new tls.TLSSocket(null);const t=typeof s.getSession;s.destroy();return t;}),
  setSession:captureErr(()=>{const s=new tls.TLSSocket(null);const t=typeof s.setSession;s.destroy();return t;}),
};
state.destroyIdempotent=captureErr(()=>{const s=new tls.TLSSocket(null);s.destroy();s.destroy();return s.destroyed;});
function finish(){
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);
}
finish();`;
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
  assert.equal(ref.types.setSession.ok,true);
  assert.equal(ref.types.setSession.value,"function");
  assert.equal(ref.setSessionBefore.buffer.ok,true);
  assert.equal(ref.afterDestroy.setSessionBuffer.ok,true);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
