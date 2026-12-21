// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-child-diagnostics-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const writer = process.argv[2] === "writer";

if (writer) {
  const out = Buffer.from([0x00,0xff,0x80,0xc3,0x28,0x0a]);
  const err = Buffer.from([0xfe,0x00,0x0d,0x0a,0xe2,0x82,0xac,0x0a]);
  const text = "utf8-Ω-€-\u0000-end\n";
  process.stdout.write(out);
  process.stdout.write(text, "utf8");
  process.stderr.write(err);
  process.stderr.write(text, "utf8");
  console.error("console-error-line");
  setImmediate(()=>{
    if (typeof cavettoEmit==="function") {
      const complete=JSON.stringify({status:"PASS",writer:true});
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",complete],["insert",1,2,null]]));
    }
  });
} else {
  const {spawn,ChildProcess}=process.getBuiltinModule("child_process");
  const dc=process.getBuiltinModule("diagnostics_channel");
  const target=typeof cavettoEmit==="function" ? "/app/entry.cjs" : __filename;
  const file=process.execPath,args=[target,"writer"];
  const seen=[],events=[],syncOrder=[];
  const onSpawn=(msg)=>{
    seen.push(msg.process);
    events.push(msg);
    syncOrder.push("construct");
  };
  dc.subscribe("child_process",onSpawn);
  const tc=dc.tracingChannel("child_process.spawn");
  const onStart=(msg)=>{seen.push(msg.process);events.push(msg);syncOrder.push("start");};
  const onEnd=(msg)=>{seen.push(msg.process);events.push(msg);syncOrder.push("end");};
  const onError=(msg)=>{seen.push(msg.process);events.push(msg);syncOrder.push("error");};
  tc.subscribe({start:onStart,end:onEnd,error:onError,asyncStart:onError,asyncEnd:onError});
  const child=spawn(file,args);
  const immediate=syncOrder.slice();
  const outChunks=[],errChunks=[],order=[];
  child.stdout.on("data",chunk=>outChunks.push(Buffer.from(chunk)));
  child.stderr.on("data",chunk=>errChunks.push(Buffer.from(chunk)));
  child.on("exit",()=>order.push("exit"));
  child.on("close",(code,signal)=>{
    order.push("close");
    const state={code,signal,order,stdout:Buffer.concat(outChunks).toString("hex"),stderr:Buffer.concat(errChunks).toString("hex"),
      syncOrder:syncOrder.slice(),immediate,objectsMatch:seen.length>0&&seen.every(p=>p instanceof ChildProcess&&p===child),
      fileMatch:events.filter(e=>e.options).every(e=>e.options.file===file),
      argsMatch:events.filter(e=>e.options).every(e=>e.options.args===child.spawnargs&&Array.isArray(e.options.args)&&e.options.args.length===args.length+1&&e.options.args.every((a,i)=>a===[file,...args][i])),
      errorAbsent:events.every(e=>e.error===undefined)};
    events.length=seen.length=syncOrder.length=0;
    // A directory is not executable. Both hosts must report EACCES.
    const denied=spawn(".");
    state.denied=syncOrder.slice();
    state.deniedIdentity=seen.every(p=>p===denied);
    state.traceError=events[2]?.error?.code;
    denied.on("error",err=>{state.asyncError=err.code});
    denied.on("close",()=>{
      dc.unsubscribe("child_process",onSpawn);
      tc.unsubscribe({start:onStart,end:onEnd,error:onError,asyncStart:onError,asyncEnd:onError});
      const before=events.length;
      new ChildProcess();
      state.silent=events.length===before;
      finish(state);
    });
  });
  function finish(state){
    const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
    if(typeof cavettoEmit==='function'){
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
    }else console.log("result="+answer);
  }
}`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_NODE_ENTRY_ARGV:JSON.stringify(["/app/entry.cjs","writer"]),BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(ref.order,["exit","close"]);
  assert.equal(ref.code,0);
  assert.equal(ref.signal,null);
  assert.ok(ref.stdout.startsWith("00ff80c3280a"));
  assert.ok(ref.stderr.startsWith("fe000d0a"));
  assert.deepEqual(ref.denied,["construct","start","error"]);
  assert.equal(ref.deniedIdentity,true);
  assert.equal(ref.traceError,"EACCES");
  assert.equal(ref.asyncError,"EACCES");
  assert.deepEqual(ref.immediate,["construct","start","end"]);
  assert.deepEqual(ref.syncOrder,ref.immediate);
  for(const key of ["objectsMatch","fileMatch","argsMatch","errorAbsent","silent"])assert.equal(ref[key],true,key);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",start:ref.immediate,denied:ref.denied,error:ref.asyncError}));
}finally{rmSync(dir,{recursive:true,force:true})}
