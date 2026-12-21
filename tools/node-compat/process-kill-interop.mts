// Spec: docs/specs/node-compat.md
// process.kill reaches only live children launched by this realm. The same
// script runs under real Node and under node_async; results must be equal.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, , exe,checkout]=process.argv;
if(!exe || !checkout || process.versions.node!=="24.24.0") throw Error("Expected node_async, Node checkout and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-kill-"));
const here=import.meta.dirname;
const outfile=join(dir,"entry.cjs");
const entry="/app/entry.cjs";

// The fixture is the only process this test ever signals. Each case spawns a
// fresh child from the packaged same source; it stays alive for two seconds
// unless signaled.
const fixture=String.raw`"use strict";
const assert=require("assert").strict;
const {spawn}=require("child_process");
const {once}=require("events");

function finish(result) {
  const text=JSON.stringify(result);
  if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
  else console.log("result="+text);
}

if(process.argv[2]==="child") {
  setTimeout(()=>{},2000);
} else {
  const self=typeof cavettoEmit==="function" ? "/app/entry.cjs" : __filename;

  async function fresh() {
    const child=spawn(process.execPath,[self,"child"]);
    const spawned=once(child,"spawn");
    const exited=once(child,"exit");
    const closed=once(child,"close");
    await spawned;
    const pid=child.pid;
    assert.ok(pid>0);
    return {child,pid,exited,closed};
  }

  async function signalCase(signal) {
    const {child,pid,exited,closed}=await fresh();
    const sent=process.kill(pid,signal);
    const [code,sig]=await exited;
    const [closeCode,closeSig]=await closed;
    return {sent,killed:child.killed,exit:[code,sig],close:[closeCode,closeSig]};
  }

  async function run() {
    const report={};

    // Named default SIGTERM.
    report.defaultSignal=await signalCase(undefined);

    // Numeric 15 (SIGTERM).
    report.numericSignal=await signalCase(15);

    // Signal 0 presence check on a live child, then after its close.
    {
      const {child,pid,exited,closed}=await fresh();
      const live=process.kill(pid,0);
      const sent=process.kill(pid,"SIGTERM");
      const [code,sig]=await exited;
      const [closeCode,closeSig]=await closed;
      let afterClose;
      try { process.kill(pid,0); afterClose="ok"; }
      catch(e) { afterClose=e.code; }
      report.zeroLive={live,sent,killed:child.killed,exit:[code,sig],close:[closeCode,closeSig],afterClose};
    }

    // Unknown signal name on a live child.
    {
      const {child,pid,exited,closed}=await fresh();
      let unknown;
      try { process.kill(pid,"SIGBOGUS"); unknown="ok"; }
      catch(e) { unknown=e.code; }
      const sent=process.kill(pid,"SIGTERM");
      const [code,sig]=await exited;
      const [closeCode,closeSig]=await closed;
      report.unknownSignal={unknown,sent,killed:child.killed,exit:[code,sig],close:[closeCode,closeSig]};
    }

    // Invalid pid: non-numeric string only.
    {
      let badPid;
      try { process.kill("xyz",0); badPid="ok"; }
      catch(e) { badPid=e.code; }
      report.badPid=badPid;
    }

    return report;
  }

  run().then(report=>finish({status:"PASS",payload:JSON.stringify(report)}),
    error=>{finish({status:"FAIL",error:String(error),stack:error.stack});process.exit(1);});
}
`;

function run(command:string,args:string[]) {
  const result=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:15000,env:{
    ...process.env,BENCH_DENY:"1",BENCH_NODE_ENTRY_ARGV:JSON.stringify([entry,"child"]),
  }});
  assert.equal(result.status,0,result.error?.message??(result.stderr+result.stdout).slice(-750));
  return result.stdout;
}
function parse(out:string) {
  const line=out.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(line,out.slice(-400));
  const value=JSON.parse(line);
  assert.equal(value.status,"PASS");
  return JSON.parse(value.payload);
}
function native() {
  return parse(run(resolve(exe!),[join(here,"dist/bootstrap.js"),outfile,join(dir,"app")]));
}

try {
  writeFileSync(outfile,fixture);
  const reference=parse(run(process.execPath,[outfile]));
  const actual=native();
  assert.deepEqual(actual,reference);

  for(const key of ["defaultSignal","numericSignal"] as const) {
    const c=reference[key];
    assert.equal(c.sent,true);
    assert.equal(c.killed,false);
    assert.deepEqual(c.exit,[null,"SIGTERM"]);
    assert.deepEqual(c.close,[null,"SIGTERM"]);
  }
  assert.equal(reference.zeroLive.live,true);
  assert.equal(reference.zeroLive.sent,true);
  assert.equal(reference.zeroLive.killed,false);
  assert.deepEqual(reference.zeroLive.exit,[null,"SIGTERM"]);
  assert.deepEqual(reference.zeroLive.close,[null,"SIGTERM"]);
  assert.equal(reference.zeroLive.afterClose,"ESRCH");
  assert.equal(reference.unknownSignal.unknown,"ERR_UNKNOWN_SIGNAL");
  assert.equal(reference.unknownSignal.sent,true);
  assert.equal(reference.unknownSignal.killed,false);
  assert.deepEqual(reference.unknownSignal.exit,[null,"SIGTERM"]);
  assert.deepEqual(reference.unknownSignal.close,[null,"SIGTERM"]);
  assert.equal(reference.badPid,"ERR_INVALID_ARG_TYPE");

  console.log(JSON.stringify({status:"PASS",cases:Object.keys(reference).length,exit:reference.defaultSignal.exit}));
} finally {rmSync(dir,{recursive:true,force:true});}
