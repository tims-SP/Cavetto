// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-module-diagnostics-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const dc=process.getBuiltinModule("diagnostics_channel");
const Module=process.getBuiltinModule("module");
const createRequire=Module.createRequire;
const trace=dc.tracingChannel("module.require");
const state={};
const load=createRequire("/cavetto/entry.cjs");
const parent=new Module("/cavetto/entry.cjs");
parent.filename="/cavetto/entry.cjs";

const parentReq=parent.require.bind(parent);
const events=[];
let firstEvent;
state.sameRef=true;
function snapshot(name,event){
  if(name==="start")firstEvent=event;
  state.sameRef&&=firstEvent===event;
  events.push({name,keys:Object.keys(event).sort(),id:event.id,parent:event.parentFilename,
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
const httpResult=load("http");
state.resultIdentity=firstEvent.result===httpResult;
state.sameModule=httpResult===load("node:http")&&httpResult===load("http")&&parentReq("http")===httpResult;
try{load("does-not-exist-package-xyz")}catch(e){
  state.errorIdentity=firstEvent.error===e;
  state.errorCode=e.code;
}
let before=events.length;
load.resolve("http");
state.resolveEvent=before!==events.length;
trace.unsubscribe(handlers);
before=events.length;
load("node:http");
state.silenceCount=events.length-before;
state.events=events;
state.asyncEvents=events.filter(e=>e.name.startsWith("async")).length;
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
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
  assert.equal(ref.sameRef,true);
  assert.equal(ref.sameModule,true);
  assert.equal(ref.errorIdentity,true);
  assert.equal(ref.resultIdentity,true);
  assert.equal(ref.events.length,11);
  assert.deepEqual(ref.events.slice(-3).map((item:{name:string})=>item.name),["start","error","end"]);
  assert.equal(ref.silenceCount,0);
  assert.equal(ref.resolveEvent,false);
  assert.equal(ref.asyncEvents,0);
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",pairs:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
