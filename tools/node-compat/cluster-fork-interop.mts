// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {readFileSync,mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (process.platform!=="linux" || !executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-cluster-fork-interop-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`
const cluster = process.getBuiltinModule("cluster");
if (cluster.isWorker) {
  const events = [];
  process.on("disconnect", () => {
    events.push("disconnect");
    process.exit(0);
  });
  process.on("message", (msg) => {
    events.push("message");
    const parsed = msg;
    cluster.worker.send({
      status: "PASS",
      workerId: cluster.worker.id,
      isWorker: cluster.isWorker,
      mark: process.env.MARK,
      differentPid: process.env.PREVIOUS !== String(process.pid),
      ping: parsed.ping
    });
  });
} else {
  const events = [];
  const worker = cluster.fork({MARK: "child", PREVIOUS: String(process.pid)});
  const checks = {
    status: "PASS",
    forkOnline: false,
    workerConnectedBeforeDisconnect: false,
    workerConnectedAfterDisconnect: false,
    workersMembership: false,
    onlineBeforeMessage: false,
    messageBeforeDisconnect: false,
    disconnectBeforeExit: false,
    gotReply: false,
    reply: null,
    ordering: events
  };
  cluster.on("fork", (w) => { if(w===worker)events.push("fork"); });
  worker.on("online", () => {
    events.push("online");
    checks.forkOnline = true;
    checks.workerConnectedBeforeDisconnect = worker.isConnected();
    checks.workersMembership = cluster.workers[worker.id] === worker;
    worker.send({ping: "pong"});
  });
  worker.on("message", (data) => {
    events.push("message");
    checks.messageBeforeDisconnect = events.indexOf("online") !== -1;
    checks.gotReply = true;
    checks.onlineBeforeMessage = events.indexOf("online") < events.indexOf("message");
    checks.reply = data;
    worker.disconnect();
  });
  worker.on("disconnect", () => {
    events.push("disconnect");
    checks.workerConnectedAfterDisconnect = worker.isConnected();
    checks.registeredAtDisconnect = cluster.workers[worker.id] === worker;
  });
  worker.on("exit", (code, signal) => {
    events.push("exit");
    checks.disconnectBeforeExit = events.indexOf("disconnect") !== -1;
    checks.connectedAtExit = worker.isConnected();
    checks.registeredAtExit = !!cluster.workers[worker.id];
    checks.exitCode = code;
    checks.exitSignal = signal;
    const text = JSON.stringify(checks);
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
    } else {
      console.log("result=" + text);
    }
  });
}`;
const report=String.raw`
function emit(result){
  const text=JSON.stringify(result);
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
  }else console.log("result="+text);
}
`;
const pair=report+String.raw`
const cluster=process.getBuiltinModule("cluster");
if(cluster.isWorker){
  const results={mark:process.env.MARK,id:cluster.worker.id,pid:process.pid,sendResults:[]};
  process.on("message",(msg)=>{
    if(msg&&msg.type==="echo-nested"){
      let sync=true;
      process.send({type:"nested-echo",value:msg.value},(error)=>{
        results.callbackAsync=!sync && error===null;
        for(const bad of [undefined,function(){}]){
          try{process.send(bad)}catch(err){results.sendResults.push(err.code)}
        }
        process.send({type:"result",results});
      });
      sync=false;
    }
  });
  process.send({type:"ready"});
}else{
  const workers=[1,2].map(n=>cluster.fork({MARK:"worker-"+n}));
  const pids=new Set([process.pid]);
  const rows=[];
  for(const w of workers){
    let nested;
    w.on("message",msg=>{
      if(msg.type==="ready") w.send({type:"echo-nested",value:{to:[w.id]}});
      if(msg.type==="nested-echo") nested=msg.value;
      if(msg.type==="result"){
        const {id,pid,mark,sendResults,callbackAsync}=msg.results;
        pids.add(pid);
        rows.push({id,mark,sendResults,callbackAsync,nested,same:id===w.id && pid===w.process.pid});
        w.disconnect();
      }
    });
    w.on("exit",(code,signal)=>{
      if(code!==0||signal!==null)throw Error("abnormal exit");
      if(workers.every(worker=>worker.isDead())){
        rows.sort((a,b)=>a.id-b.id);
        emit({status:"PASS",rows,pids:pids.size,remaining:Object.keys(cluster.workers)});
      }
    });
  }
}
`;
const nested=report+String.raw`
const cluster=process.getBuiltinModule('cluster');
const {spawn}=process.getBuiltinModule('child_process');
const role=process.argv[2];

if(!role){
  const child=spawn(process.execPath,[process.argv[1],"primary"],{detached:true,stdio:["ignore","ignore","ignore","ipc"]});
  let summary=null;
  child.on("message",(m)=>{summary=m;});
  child.on("exit",(code)=>{
    const ok=code===0 && child.pid!==process.pid && summary&&summary.phase==="done"&&summary.status==="ok"&&summary.code===0&&summary.differentPids===true&&summary.workerMark==="marked"&&summary.disconnected===true;
    emit({status:ok?"PASS":"FAIL",phase:summary?summary.phase:"none",workerMark:summary?summary.workerMark:null,disconnected:summary?summary.disconnected:false,differentPids:summary?summary.differentPids:false,code:summary?summary.code:code});
  });
}else if(cluster.isPrimary){
  const primaryPid=process.pid;
  const worker=cluster.fork();
  let workerMark=null,disconnected=false,phase="init";
  worker.on("message",(m)=>{
    if(m&&m.type==="pong"){
      workerMark=m.mark;phase="pong";
      worker.disconnect();
    }
  });
  cluster.on("disconnect",()=>{disconnected=true;});
  cluster.on("exit",(w,code)=>{
    phase="done";
    process.send({phase,status:"ok",code,workerMark,disconnected,differentPids:worker.process.pid!==primaryPid});
  });
  worker.send({type:"ping"});
}else{
  process.on("message",(m)=>{
    if(m&&m.type==="ping")process.send({type:"pong",mark:"marked"});
  });
}
`;
const deniedPrimary=report+String.raw`
const {spawn}=process.getBuiltinModule("child_process");
let sync=true;
const child=spawn(process.execPath,[process.argv[1],"wrong"],{detached:true,stdio:["ignore","ignore","ignore","ipc"]});
child.on("spawn",()=>{throw Error("unexpected grant")});
child.on("error",error=>emit({status:"PASS",code:error.code,async:!sync}));
sync=false;
`;
const stopGroup=report+String.raw`
const cluster=process.getBuiltinModule("cluster");
if(cluster.isWorker){
  process.send({worker:process.pid});
  setInterval(()=>{},1000);
}else if(process.argv[2]){
  const worker=cluster.fork();
  worker.on("message",msg=>process.send(msg));
}else{
  const child=process.getBuiltinModule("child_process").spawn(
    process.execPath,[process.argv[1],"primary"],{detached:true,stdio:["ignore","ignore","ignore","ipc"]});
  let worker;
  child.on("message",msg=>{
    worker=msg.worker;
    if(!child.kill("SIGKILL"))throw Error("group signal failed");
  });
  child.on("exit",(code,signal)=>emit({status:"PASS",code,signal,worker,primary:child.pid}));
}
`;
const denied=report+String.raw`
const cluster=process.getBuiltinModule("cluster");
if(!cluster.isPrimary) throw Error("unauthorized launch");
let sync=true;
const worker=cluster.fork();
worker.on("online",()=>{throw Error("unauthorized online")});
worker.on("error",error=>emit({status:"PASS",code:error.code,async:!sync,removed:!cluster.workers[worker.id]}));
sync=false;
`;
function run(cmd:string,args:string[],cwd:string,grant=true,supervisor=false) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_CLUSTER:grant?"1":"0",BENCH_CLUSTER_PRIMARY:supervisor?"1":"0",
      BENCH_NODE_ENTRY_ARGV:JSON.stringify(supervisor?["/app/entry.cjs","primary"]:["/app/entry.cjs"])}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(line);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.equal(actual.status,"PASS");
  assert.equal(ref.status,"PASS");
  assert.deepEqual(actual,ref);
  assert.equal(actual.forkOnline,true);
  assert.equal(actual.workerConnectedBeforeDisconnect,true);
  assert.equal(actual.workerConnectedAfterDisconnect,false);
  assert.equal(actual.workersMembership,true);
  assert.equal(actual.registeredAtDisconnect,false);
  assert.equal(actual.onlineBeforeMessage,true);
  assert.equal(actual.messageBeforeDisconnect,true);
  assert.equal(actual.disconnectBeforeExit,true);
  assert.equal(actual.gotReply,true);
  assert.equal(actual.reply.isWorker,true);
  assert.equal(actual.reply.mark,"child");
  assert.equal(actual.reply.differentPid,true);
  assert.equal(actual.reply.ping,"pong");
  assert.equal(actual.reply.workerId,1);
  assert.deepEqual(actual.ordering,["fork","online","message","disconnect","exit"]);
  const hostArgs=[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")];
  writeFileSync(probe,pair);
  const both=run(process.execPath,[probe],dir);
  assert.deepEqual(both,{status:"PASS",pids:3,remaining:[],rows:[1,2].map(id=>({
    id,mark:"worker-"+id,nested:{to:[id]},callbackAsync:true,same:true,sendResults:["ERR_MISSING_ARGS","ERR_INVALID_ARG_TYPE"]
  }))});
  assert.deepEqual(run(resolve(executable),hostArgs,dir),both);
  writeFileSync(probe,nested);
  const nestedRef=run(process.execPath,[probe],dir);
  assert.deepEqual(nestedRef,{status:"PASS",phase:"done",workerMark:"marked",disconnected:true,differentPids:true,code:0});
  assert.deepEqual(run(resolve(executable),hostArgs,dir,false,true),nestedRef);
  writeFileSync(probe,deniedPrimary);
  for(const supervisor of [false,true]){
    assert.deepEqual(run(resolve(executable),hostArgs,dir,false,supervisor),{status:"PASS",code:"EACCES",async:true});
  }
  writeFileSync(probe,stopGroup);
  const stopped=run(resolve(executable),hostArgs,dir,false,true);
  assert.equal(stopped.signal,"SIGKILL");
  assert.equal(stopped.code,null);
  assert.ok(Number.isInteger(stopped.worker) && stopped.worker>0 && stopped.worker!==stopped.primary);
  // A container init may defer reaping a dead grandchild.
  for(let i=0;;i++){
    try{
      const status=readFileSync("/proc/"+stopped.worker+"/status","utf8");
      if(/^State:\s+[ZX]/m.test(status))break;
    }catch(error){
      if((error as NodeJS.ErrnoException).code==="ENOENT")break;
      throw error;
    }
    assert.ok(i<100,"nested process survived group termination");
    await new Promise(done=>setTimeout(done,10));
  }
  writeFileSync(probe,denied);
  assert.deepEqual(run(resolve(executable),hostArgs,dir,false),{status:"PASS",code:"EACCES",async:true,removed:true});
  console.log(JSON.stringify({status:"PASS",group:stopped.signal,nested:nestedRef.status,distinctPids:both.pids,denied:true,ordering:actual.ordering,workerId:actual.reply.workerId}));
}finally{rmSync(dir,{recursive:true,force:true})}
