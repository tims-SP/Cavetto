// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-tls-ticket-keys-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const state={};
const tls=process.getBuiltinModule('tls');
const errShape=e=>({name:e?.name??null,code:e?.code??null});
const captureErr=f=>{try{const value=f();return {ok:true,value};}catch(e){return {ok:false,error:errShape(e)};}};
const isUint8=value=>value instanceof Uint8Array;
const summary=b=>b===undefined?null:{isBuffer:Buffer.isBuffer(b),isUint8:isUint8(b),length:b?.length??null};
state.newServerHasTicketKeys = captureErr(()=>{
  const s=new tls.Server();
  const out={hasMethod:typeof s.setTicketKeys==='function'&&typeof s.getTicketKeys==='function'};
  if(out.hasMethod){
    const keys=s.getTicketKeys();
    out.defaultKeys={summary:summary(keys),buffer:Buffer.isBuffer(keys),uint8:isUint8(keys)};
  }
  return out;
});
state.createServerDefaultKeys = captureErr(()=>{
  const s=tls.createServer({});
  const keys=s.getTicketKeys();
  return {summary:summary(keys),buffer:Buffer.isBuffer(keys),uint8:isUint8(keys)};
});
state.constructorKeysAccepted = captureErr(()=>{
  const keys=Buffer.alloc(48);
  for(let i=0;i<keys.length;i++) keys[i]=i+1;
  const s=tls.createServer({ticketKeys:keys});
  const out={getterSummary:summary(s.getTicketKeys())};
  s.close?.();
  return out;
});
state.setTicketKeysBuffer = captureErr(()=>{
  const s=new tls.Server();
  const keys=Buffer.alloc(48);
  for(let i=0;i<keys.length;i++) keys[i]=(i*7+3)&0xff;
  const ret=s.setTicketKeys(keys);
  const out={retIsUndefined:ret===undefined,getterSummary:summary(s.getTicketKeys())};
  return out;
});
state.setTicketKeysUint16Array = captureErr(()=>{
  const s=new tls.Server();
  const keys=new Uint16Array(24);
  for(let i=0;i<keys.length;i++) keys[i]=i+1;
  const ret=s.setTicketKeys(keys);
  const out={retIsUndefined:ret===undefined,getterSummary:summary(s.getTicketKeys())};
  return out;
});
state.setTicketKeysOffsetSlice = captureErr(()=>{
  const s=new tls.Server();
  const backing=Buffer.alloc(64);
  for(let i=0;i<backing.length;i++) backing[i]=(i*11+5)&0xff;
  const slice=backing.subarray(8,8+48);
  const ret=s.setTicketKeys(slice);
  const keys=s.getTicketKeys();
  const matches=keys.length===48&&slice.length===48&&keys.every((v,i)=>v===slice[i]);
  return {retIsUndefined:ret===undefined,getterSummary:summary(keys),matches};
});
state.setTicketKeysDataView = captureErr(()=>{
  const s=new tls.Server();
  const backing=Buffer.alloc(64);
  for(let i=0;i<backing.length;i++) backing[i]=(i*13+7)&0xff;
  const view=new DataView(backing.buffer,backing.byteOffset+4,48);
  const expected=Buffer.from(backing.subarray(4,4+48));
  const ret=s.setTicketKeys(view);
  const keys=s.getTicketKeys();
  const matches=keys.length===48&&keys.every((v,i)=>v===expected[i]);
  return {retIsUndefined:ret===undefined,getterSummary:summary(keys),matches};
});
state.setTicketKeysUint8ArrayOffset = captureErr(()=>{
  const s=new tls.Server();
  const backing=new Uint8Array(64);
  for(let i=0;i<backing.length;i++) backing[i]=(i*17+9)&0xff;
  const slice=backing.subarray(12,12+48);
  const ret=s.setTicketKeys(slice);
  const keys=s.getTicketKeys();
  const matches=keys.length===48&&keys.every((v,i)=>v===slice[i]);
  return {retIsUndefined:ret===undefined,getterSummary:summary(keys),matches};
});
state.setTicketKeysConstructorKeys = captureErr(()=>{
  const keys=Buffer.alloc(48);
  for(let i=0;i<keys.length;i++) keys[i]=(i*3+1)&0xff;
  const s=tls.createServer({ticketKeys:keys});
  const got=s.getTicketKeys();
  const matches=got.length===48&&got.every((v,i)=>v===keys[i]);
  return {getterSummary:summary(got),matches};
});
state.setTicketKeysErrInvalidArgTypeMissing = captureErr(()=>{
  const s=new tls.Server();
  s.setTicketKeys();
  return {noThrow:true};
});
state.setTicketKeysErrInvalidArgTypeNonNull = captureErr(()=>{
  const s=new tls.Server();
  s.setTicketKeys(null);
  return {noThrow:true};
});
state.setTicketKeysErrInvalidArgTypeNumber = captureErr(()=>{
  const s=new tls.Server();
  s.setTicketKeys(1);
  return {noThrow:true};
});
state.setTicketKeysErrInvalidArgTypeString = captureErr(()=>{
  const s=new tls.Server();
  s.setTicketKeys('x'.repeat(48));
  return {noThrow:true};
});
state.setTicketKeysErrInternalAssertionWrongSize = captureErr(()=>{
  const s=new tls.Server();
  s.setTicketKeys(Buffer.alloc(47));
  return {noThrow:true};
});
state.setTicketKeysErrInternalAssertionTooLarge = captureErr(()=>{
  const s=new tls.Server();
  s.setTicketKeys(Buffer.alloc(49));
  return {noThrow:true};
});
state.setTicketKeysErrInternalAssertionEmpty = captureErr(()=>{
  const s=new tls.Server();
  s.setTicketKeys(Buffer.alloc(0));
  return {noThrow:true};
});
state.perServerIsolation = captureErr(()=>{
  const a=new tls.Server();
  const b=new tls.Server();
  const keysA=Buffer.alloc(48);
  for(let i=0;i<keysA.length;i++) keysA[i]=(i*19+2)&0xff;
  const keysB=Buffer.alloc(48);
  for(let i=0;i<keysB.length;i++) keysB[i]=(i*23+4)&0xff;
  a.setTicketKeys(keysA);
  b.setTicketKeys(keysB);
  const gotA=a.getTicketKeys();
  const gotB=b.getTicketKeys();
  const aMatches=gotA.length===48&&gotA.every((v,i)=>v===keysA[i]);
  const bMatches=gotB.length===48&&gotB.every((v,i)=>v===keysB[i]);
  let differs=false;
  for(let i=0;i<48;i++) if(gotA[i]!==gotB[i]){differs=true;break;}
  return {aMatches,bMatches,differs};
});
state.getterCopyIndependence = captureErr(()=>{
  const s=new tls.Server();
  const keys=Buffer.alloc(48);
  for(let i=0;i<keys.length;i++) keys[i]=(i*29+6)&0xff;
  s.setTicketKeys(keys);
  const first=s.getTicketKeys();
  first[0]^=0xff;
  first[47]^=0xff;
  const second=s.getTicketKeys();
  const matches=second.length===48&&second.every((v,i)=>v===keys[i]);
  return {matches,secondSummary:summary(second)};
});
state.setterCopyIndependence = captureErr(()=>{
  const s=new tls.Server();
  const keys=Buffer.alloc(48);
  for(let i=0;i<keys.length;i++) keys[i]=(i*31+8)&0xff;
  s.setTicketKeys(keys);
  keys[0]^=0xff;
  keys[47]^=0xff;
  const got=s.getTicketKeys();
  const expected=Buffer.alloc(48);
  for(let i=0;i<expected.length;i++) expected[i]=(i*31+8)&0xff;
  const matches=got.length===48&&got.every((v,i)=>v===expected[i]);
  return {matches,gotSummary:summary(got)};
});
state.constructorKeysCopyIndependence = captureErr(()=>{
  const keys=Buffer.alloc(48);
  for(let i=0;i<keys.length;i++) keys[i]=(i*37+10)&0xff;
  const s=tls.createServer({ticketKeys:keys});
  keys[0]^=0xff;
  keys[47]^=0xff;
  const got=s.getTicketKeys();
  const expected=Buffer.alloc(48);
  for(let i=0;i<expected.length;i++) expected[i]=(i*37+10)&0xff;
  const matches=got.length===48&&got.every((v,i)=>v===expected[i]);
  return {matches,gotSummary:summary(got)};
});
state.getterReturnType = captureErr(()=>{
  const s=new tls.Server();
  const got=s.getTicketKeys();
  return {isBuffer:Buffer.isBuffer(got),isUint8:isUint8(got),length:got.length};
});
state.createServerKeysCopyIndependence = captureErr(()=>{
  const keys=Buffer.alloc(48);
  for(let i=0;i<keys.length;i++) keys[i]=(i*41+12)&0xff;
  const s=tls.createServer({ticketKeys:keys});
  const first=s.getTicketKeys();
  first[0]^=0xff;
  const second=s.getTicketKeys();
  const expected=Buffer.alloc(48);
  for(let i=0;i<expected.length;i++) expected[i]=(i*41+12)&0xff;
  const matches=second.length===48&&second.every((v,i)=>v===expected[i]);
  return {matches,secondSummary:summary(second)};
});
state.constructorBoundary=[false,0,"",1,Buffer.alloc(47),Buffer.alloc(49)].map(ticketKeys=>
  captureErr(()=>tls.createServer({ticketKeys}).getTicketKeys().length));
state.contextBoundary=[false,0,"",1,Buffer.alloc(47),Buffer.alloc(49)].map(ticketKeys=>
  captureErr(()=>{tls.createSecureContext({ticketKeys});return true}));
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
  assert.equal(ref.newServerHasTicketKeys.ok,true);
  assert.equal(ref.newServerHasTicketKeys.value.hasMethod,true);
  assert.equal(ref.newServerHasTicketKeys.value.defaultKeys.buffer,true);
  assert.equal(ref.createServerDefaultKeys.ok,true);
  assert.equal(ref.createServerDefaultKeys.value.buffer,true);
  assert.equal(ref.createServerDefaultKeys.value.uint8,true);
  assert.equal(ref.constructorKeysAccepted.ok,true);
  assert.equal(ref.setTicketKeysBuffer.ok,true);
  assert.equal(ref.setTicketKeysBuffer.value.retIsUndefined,true);
  assert.equal(ref.setTicketKeysUint16Array.ok,true);
  assert.equal(ref.setTicketKeysUint16Array.value.retIsUndefined,true);
  assert.equal(ref.setTicketKeysOffsetSlice.ok,true);
  assert.equal(ref.setTicketKeysOffsetSlice.value.matches,true);
  assert.equal(ref.setTicketKeysDataView.ok,true);
  assert.equal(ref.setTicketKeysDataView.value.matches,true);
  assert.equal(ref.setTicketKeysUint8ArrayOffset.ok,true);
  assert.equal(ref.setTicketKeysUint8ArrayOffset.value.matches,true);
  assert.equal(ref.setTicketKeysConstructorKeys.ok,true);
  assert.equal(ref.setTicketKeysConstructorKeys.value.matches,true);
  assert.equal(ref.setTicketKeysErrInvalidArgTypeMissing.ok,false);
  assert.equal(ref.setTicketKeysErrInvalidArgTypeMissing.error.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.setTicketKeysErrInvalidArgTypeNonNull.ok,false);
  assert.equal(ref.setTicketKeysErrInvalidArgTypeNonNull.error.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.setTicketKeysErrInvalidArgTypeNumber.ok,false);
  assert.equal(ref.setTicketKeysErrInvalidArgTypeNumber.error.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.setTicketKeysErrInvalidArgTypeString.ok,false);
  assert.equal(ref.setTicketKeysErrInvalidArgTypeString.error.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.setTicketKeysErrInternalAssertionWrongSize.ok,false);
  assert.equal(ref.setTicketKeysErrInternalAssertionWrongSize.error.code,"ERR_INTERNAL_ASSERTION");
  assert.equal(ref.setTicketKeysErrInternalAssertionTooLarge.ok,false);
  assert.equal(ref.setTicketKeysErrInternalAssertionTooLarge.error.code,"ERR_INTERNAL_ASSERTION");
  assert.equal(ref.setTicketKeysErrInternalAssertionEmpty.ok,false);
  assert.equal(ref.setTicketKeysErrInternalAssertionEmpty.error.code,"ERR_INTERNAL_ASSERTION");
  assert.equal(ref.perServerIsolation.ok,true);
  assert.deepEqual(ref.perServerIsolation.value,{aMatches:true,bMatches:true,differs:true});
  assert.equal(ref.getterCopyIndependence.ok,true);
  assert.equal(ref.getterCopyIndependence.value.matches,true);
  assert.equal(ref.setterCopyIndependence.ok,true);
  assert.equal(ref.setterCopyIndependence.value.matches,true);
  assert.equal(ref.constructorKeysCopyIndependence.ok,true);
  assert.equal(ref.constructorKeysCopyIndependence.value.matches,true);
  assert.equal(ref.getterReturnType.ok,true);
  assert.equal(ref.getterReturnType.value.isBuffer,true);
  assert.equal(ref.getterReturnType.value.isUint8,true);
  assert.equal(ref.getterReturnType.value.length,48);
  assert.equal(ref.createServerKeysCopyIndependence.ok,true);
  assert.equal(ref.createServerKeysCopyIndependence.value.matches,true);
  assert.deepEqual(ref.constructorBoundary.slice(0,3),Array(3).fill({ok:true,value:48}));
  assert.deepEqual(ref.contextBoundary.slice(0,4),Array(4).fill({ok:false,error:{name:"TypeError",code:"ERR_INVALID_ARG_TYPE"}}));
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
