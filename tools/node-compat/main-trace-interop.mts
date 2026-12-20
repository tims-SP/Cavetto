// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdirSync,mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import config from "./build.cjs";

const arg = process.argv[2];
if (!arg || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const exe = resolve(arg);
const target = String.raw`'use strict';
const dc=process.getBuiltinModule("diagnostics_channel");
const trace=dc.tracingChannel("module.require");
const events=[];
let firstEvent;
const state={sameRef:true,events};
function snapshot(name,event){
  if(name==="start")firstEvent=event;
  state.sameRef&&=firstEvent===event;
  events.push({name,keys:Object.keys(event).sort(),id:event.id,
    parentMatches:event.parentFilename===__filename,
    nullPrototype:Object.getPrototypeOf(event)===null});
}
const handlers={
  start(event){snapshot("start",event)},
  end(event){snapshot("end",event)},
  asyncStart(event){snapshot("asyncStart",event)},
  asyncEnd(event){snapshot("asyncEnd",event)},
  error(event){snapshot("error",event)},
};
trace.subscribe(handlers);
const first=require("http");
state.firstIdentity=firstEvent.result===first;
const second=require("http");
state.secondIdentity=firstEvent.result===second&&first===second;
state.cached=!Object.hasOwn(require.cache,require.resolve("http"));
const third=require("node:http");
state.thirdIdentity=firstEvent.result===third&&first===third;
state.eventCount=events.length;
state.ids=events.map(e=>e.id);
state.parents=events.map(e=>e.parentMatches);
trace.unsubscribe(handlers);
const before=events.length;
const fourth=require("http");
state.silenceCount=events.length-before;
state.fourthIdentity=fourth===first;
state.mainFilename=process.getBuiltinModule("path").basename(__filename);
globalThis.events.push(["trace",state]);
globalThis.events.push(["sync",typeof process.mainModule.exports]);
Promise.resolve().then(()=>globalThis.events.push("promise"));
setImmediate(()=>{
  const json=JSON.stringify({status:"PASS",payload:JSON.stringify(globalThis.events)});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
  else console.log("result="+json);
});`;
const launch = String.raw`globalThis.events=[];
const m=process.getBuiltinModule('module');
const fs=process.getBuiltinModule('fs'),path=process.getBuiltinModule('path');
const pkg=path.join(process.cwd(),"cjs");
fs.mkdirSync(pkg,{recursive:true});
fs.writeFileSync(path.join(pkg,'package.json'),JSON.stringify({main:"first.cjs"}));
m.runMain(pkg);
m.runMain(path.join(pkg,"first.cjs"));
globalThis.events.push(["sync",process.mainModule.exports.value]);`;
const dir=mkdtempSync(join(tmpdir(),"cavetto-main-trace-interop-"));
function run(cmd:string,args:string[]) {
  const r=spawnSync(cmd,args,{cwd:dir,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1600));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS");
  return JSON.parse(outer.payload);
}
try{
  mkdirSync(join(dir,"cjs"));
  writeFileSync(join(dir,"cjs","first.cjs"),target);
  writeFileSync(join(dir,"launch.cjs"),launch);
  const ref=run(process.execPath,[join(dir,"launch.cjs")]);
  assert.equal(ref.length,4);
  const refTrace=ref[0];
  assert.equal(refTrace[0],"trace");
  const traceState=refTrace[1];
  assert.equal(traceState.sameRef,true);
  assert.equal(traceState.firstIdentity,true);
  assert.equal(traceState.secondIdentity,true);
  assert.equal(traceState.thirdIdentity,true);
  assert.equal(traceState.cached,true);
  assert.equal(traceState.silenceCount,0);
  assert.equal(traceState.fourthIdentity,true);
  assert.equal(traceState.eventCount,6);
  assert.deepEqual(traceState.ids,["http","http","http","http","node:http","node:http"]);
  assert.deepEqual(traceState.parents,Array(6).fill(true));
  assert.equal(traceState.mainFilename,"first.cjs");
  const original=process.cwd();
  let banner;
  process.chdir(dir);
  try{banner=await config.mainBanner(["./cjs/first.cjs"]);}finally{process.chdir(original);}
  writeFileSync(join(dir,"guest.cjs"),banner+"\n"+launch);
  const actual=run(exe,[join(import.meta.dirname,"dist/bootstrap.js"),join(dir,"guest.cjs"),join(dir,"app")]);
  assert.deepEqual(actual,ref);
  assert.deepEqual(actual.slice(1),[["sync","object"],["sync",null],"promise"]);
  console.log(JSON.stringify({status:"PASS",events:actual}));
}finally{rmSync(dir,{recursive:true,force:true});}
