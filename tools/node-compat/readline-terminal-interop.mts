// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-readline-terminal-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
function exercise(readline){
  const PassThrough = process.getBuiltinModule("stream").PassThrough;
  const events = [];

  function makeMockInput() {
    const input = new PassThrough();
    let rawMode = false;
    const calls = [];
    input.setRawMode = function setRawMode(mode) {
      calls.push(mode ? "raw:true" : "raw:false");
      events.push("setRawMode:" + (mode ? "true" : "false"));
      rawMode = mode;
      if (mode) {
        events.push("raw:true(set)");
      }
      return this;
    };
    input._getRawMode = function getRawMode() {
      return rawMode;
    };
    input._rawCalls = calls;
    return input;
  }

  const input = makeMockInput();
  const output = new PassThrough();
  const keypressCounts = [];

  const rl = readline.createInterface({
    input,
    output,
    terminal: true
  });

  events.push("afterCreate:closed=" + rl.closed + ":terminal=" + rl.terminal);
  const listenersAfterCreate = input.listeners("keypress").length;
  const dataListenersAfterCreate = input.listeners("data").length;

  let lineCount = 0;
  rl.on("line", function onLine(line) {
    lineCount++;
    events.push("line:" + JSON.stringify(line));
  });
  rl.on("close", function onClose() {
    events.push("close");
    const kp = input.listeners("keypress").length;
    keypressCounts.push(kp);
    events.push("close:keypressListeners=" + kp);
  });

  events.push("beforePause");
  rl.pause();
  events.push("afterPause:paused=" + (rl.paused ? "1" : "0") + ":keypress=" + input.listeners("keypress").length);

  events.push("beforeResume");
  rl.resume();
  events.push("afterResume:paused=" + (rl.paused ? "1" : "0") + ":keypress=" + input.listeners("keypress").length);

  // Close with raw mode true -> setRawMode(false) expected
  events.push("beforeClose");
  rl.close();
  events.push("afterClose:closed=" + rl.closed + ":keypress=" + input.listeners("keypress").length);
  rl.close();
  events.push("afterRepeatClose:closed=" + rl.closed);

  const rawCallsAfterFirstClose = input._rawCalls.slice();
  const keypressAfterClose = input.listeners("keypress").length;
  const dataAfterClose = input.listeners("data").length;

  // Reuse the same input stream for a second readline instance.
  const rl2 = readline.createInterface({
    input,
    output,
    terminal: true
  });
  events.push("rl2:created:keypress=" + input.listeners("keypress").length + ":data=" + input.listeners("data").length);

  let rl2LineCount = 0;
  const rl2Lines = [];
  rl2.on("line", function onLine2(line) {
    rl2LineCount++;
    rl2Lines.push(line);
    events.push("rl2:line:" + JSON.stringify(line));
  });
  rl2.on("close", function onClose2() {
    events.push("rl2:close:keypress=" + input.listeners("keypress").length);
  });

  // Feed a line plus one third of a UTF-8 snowman while rl is still closed/rl2 open,
  // then complete the snowman so rl2 observes the full character.
  input.write("alpha\n");
  input.write(Buffer.from([0xe2]));
  input.write(Buffer.from([0x98, 0x83]));
  input.write("beta\n");

  events.push("rl2:beforeClose");
  rl2.close();
  events.push("rl2:afterClose:keypress=" + input.listeners("keypress").length + ":data=" + input.listeners("data").length);

  // No duplicate events after reopen/close cycles.
  const totalKeypressAfterAll = input.listeners("keypress").length;
  const totalDataAfterAll = input.listeners("data").length;

  return {
    events,
    lineCount,
    rl2LineCount,
    rl2Lines,
    rawCallsAfterFirstClose,
    keypressAfterClose,
    dataAfterClose,
    totalKeypressAfterAll,
    totalDataAfterAll,
    listenersAfterCreate,
    dataListenersAfterCreate,
    keypressCounts,
    closed: rl.closed,
    rl2Closed: rl2.closed,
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
  console.log(JSON.stringify({status:"PASS",raw:ref.map((entry:{rawCallsAfterFirstClose:string[]})=>entry.rawCallsAfterFirstClose),events:ref.map((entry:{events:string[]})=>entry.events)}));
}finally{rmSync(dir,{recursive:true,force:true})}
