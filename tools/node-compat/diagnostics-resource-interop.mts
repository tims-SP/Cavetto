// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-diagnostics-resource-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const dc=process.getBuiltinModule("diagnostics_channel");
const dgram=process.getBuiltinModule("dgram");
const state={order:[]};
function emit(state){
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
}
state.order.push("subscribe-before");
const seen=[];
const listener=({socket})=>{seen.push(socket);state.order.push("socket")};
dc.subscribe("udp.socket",listener);
const created=dgram.createSocket("udp4");
state.order.push("after-create");
const directNew=new dgram.Socket("udp4");
state.order.push("after-direct-new");
state.socketIdentity=seen.length===2&&seen[0]===created&&seen[1]===directNew;
state.seenCount=seen.length;
state.factoryClass=created instanceof dgram.Socket;
state.directClass=directNew instanceof dgram.Socket;
const invalidErrors=[];
for(const bad of [null,undefined,{},{type:"bogus"},"bogus",42]){
  try{
    const s=dgram.createSocket(bad);
    if(s&&typeof s.close==="function")s.close();
    invalidErrors.push("created");
  }catch(e){
    invalidErrors.push([e?.name, e?.code, e?.message]);
  }
}
state.invalidErrors=invalidErrors;
dc.unsubscribe("udp.socket",listener);
state.order.push("after-unsubscribe");
const post=dgram.createSocket("udp4");
state.order.push("after-post");
state.postSeenCount=seen.length;
let closed=0;
for(const socket of [created,directNew,post]){
  socket.close(()=>{
    if(++closed===3){
      state.closureCount=closed;
      emit(state);
    }
  });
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
  assert.deepStrictEqual(ref.order,["subscribe-before","socket","after-create","socket","after-direct-new","after-unsubscribe","after-post"]);
  assert.equal(ref.socketIdentity,true);
  assert.equal(ref.factoryClass,true);
  assert.equal(ref.directClass,true);
  assert.equal(ref.seenCount,2);
  assert.equal(ref.postSeenCount,2);
  assert.equal(ref.invalidErrors.length,6);
  assert.ok(ref.invalidErrors.every((e:unknown)=>Array.isArray(e)&&e[1]==="ERR_SOCKET_BAD_TYPE"));
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",pairs:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
