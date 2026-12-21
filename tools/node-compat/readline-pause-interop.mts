// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-readline-pause-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
function exercise(readline){
  const PassThrough = process.getBuiltinModule("stream").PassThrough;
  const events = [];
  const input = new PassThrough();
  const rl = readline.createInterface({ input: input, terminal: false });
  rl.on("pause", () => events.push("pause"));
  rl.on("resume", () => events.push("resume"));
  rl.on("close", () => events.push("close"));
  const initial=[rl.closed,rl.paused];
  const returned=[rl.pause()===rl,rl.pause()===rl,rl.resume()===rl,rl.resume()===rl];
  rl.pause();
  let origPause = rl.pause;
  let pauseCalls = 0;
  let closeEvents = 0;
  rl.on("close", () => {
    closeEvents++;
    events.push("close" + closeEvents + ":" + (rl.closed ? "1" : "0") + ":" + (rl.paused ? "1" : "0") + ":" + pauseCalls);
  });
  rl.pause = function pause() {
    pauseCalls++;
    events.push("overridePause");
    return Reflect.apply(origPause, this, arguments);
  };
  rl.close();
  rl.close();
  let afterCloseError = "none";
  try {
    rl.pause();
  } catch (err) {
    afterCloseError = err.code;
  }
  let afterCloseResumeError = "none";
  try {
    rl.resume();
  } catch (err) {
    afterCloseResumeError = err.code;
  }
  return {
    events: events,
    initial,returned,pauseCalls,
    closed: rl.closed,
    paused: rl.paused,
    terminal: rl.terminal,
    inputPaused: input.isPaused(),
    afterCloseError: afterCloseError,
    afterCloseResumeError: afterCloseResumeError
  };
}
const payload = ["readline","readline/promises"].map(name=>exercise(process.getBuiltinModule(name)));
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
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
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",events:ref.map((entry:{events:string[]})=>entry.events)}));
}finally{rmSync(dir,{recursive:true,force:true})}
