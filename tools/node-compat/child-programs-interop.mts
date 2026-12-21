// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import programs from "./precompiled-programs.cjs";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-child-programs-"));

// Fixed commands whose combined stdout must be distinct per program, and whose
// stderr must expose the first AssertionError line for the thrown assertion.
const commands=[["-e","process.stdout.write(JSON.stringify([process.argv.length,process.execArgv.slice(0,1)]));require('assert').fail('first failure')"],
  ["--input-type","module","--eval","import assert from 'assert';console.log('second');assert.fail('second failure')"],
  ["--input-type","commonjs","--eval","console.log('third');require('assert').fail('third failure')"]];

const probe=String.raw`'use strict';
const {spawn,spawnSync}=process.getBuiltinModule("child_process");
const commands=${JSON.stringify(commands)};

const results=[];
let index=0;
function next(){
  if(index===commands.length)return finish();
  const args=commands[index];
  runCommand(args,(state)=>{results.push(state);index++;next();});
}
function runCommand(args,cb){
  let returned=false;
  const child=spawn(process.execPath,args);
  const outChunks=[],errChunks=[],order=[];
  child.stdout.on("data",chunk=>outChunks.push(Buffer.from(chunk)));
  child.stderr.on("data",chunk=>errChunks.push(Buffer.from(chunk)));
  child.on("exit",(code,signal)=>order.push(["exit",code,signal]));
  child.on("close",(code,signal)=>{
    order.push(["close",code,signal]);
    const stderr=Buffer.concat(errChunks).toString("utf8");
    const firstLine=stderr.split("\n").find(line=>line.startsWith("AssertionError"));
    const state={args,returned,exitCode:code,signal,order,
      stdout:Buffer.concat(outChunks).toString("utf8"),assertLine:firstLine??null};
    cb(state);
  });
  returned=true;
}
function finish(){
  const sync=spawnSync(process.execPath,commands[0],{encoding:"utf8"});
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify({results,sync:[sync.status,sync.stdout]})});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
}
next();`;

const deniedScript=String.raw`'use strict';
const {spawn}=process.getBuiltinModule("child_process");
const state={};
state.syncError=process.getBuiltinModule("child_process").spawnSync(process.execPath,["-e","1"]).error.code;
// This guest has no host command grants.
const denied=spawn(".");
denied.on("error",err=>{state.asyncError=err.code});
denied.on("close",()=>{
  // Modified code and modified args, both denied.
  const code=spawn(process.execPath,["-e","console.log('denied')"]);
  code.on("error",err=>{state.codeError=err.code});
  const args=spawn(process.execPath,[...${JSON.stringify(commands[0])},"extra"]);
  args.on("error",err=>{state.argsError=err.code});
  let pending=2;
  const done=()=>{if(--pending===0)finish();};
  code.on("close",done);args.on("close",done);
});
function finish(){
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
}`;

const table=join(dir,"programs.json");
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_NODE_PROGRAMS:table,BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  await assert.rejects(programs.compilePrograms("/app/main.cjs",[...commands,commands[0]]),/Duplicate/);
  await assert.rejects(programs.compilePrograms("/app/main.cjs",[["-e","1","extra"]]),/fixed eval/);
  await assert.rejects(programs.compilePrograms("/app/main.cjs",[["-e","require('./file')"]]),/Unsupported child import/);
  writeFileSync(table,JSON.stringify(await programs.compilePrograms("/app/main.cjs",commands)));
  writeFileSync(join(dir,"entry.cjs"),probe);
  const {results:ref,sync:expectedSync}=run(process.execPath,[join(dir,"entry.cjs")],dir);
  const {results:actual,sync}=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),join(dir,"entry.cjs"),join(dir,"app")],dir);
  assert.deepEqual(expectedSync,[1,JSON.stringify([1,["-e"]])]);
  assert.deepEqual(sync,expectedSync);
  assert.equal(actual.length,3);
  const outputs=new Set();
  for(let i=0;i<ref.length;i++){
    assert.equal(actual[i].exitCode,ref[i].exitCode);
    assert.equal(actual[i].signal,ref[i].signal);
    assert.deepEqual(actual[i].order,ref[i].order);
    assert.equal(actual[i].exitCode,1);
    assert.equal(actual[i].signal,null);
    assert.equal(actual[i].assertLine,ref[i].assertLine);
    assert.ok(actual[i].assertLine&&actual[i].assertLine.startsWith("AssertionError"),`missing AssertionError ${i}`);
    assert.equal(actual[i].stdout,ref[i].stdout);
    outputs.add(actual[i].stdout);
    assert.equal(actual[i].returned,true);
    assert.deepEqual(actual[i].order,[["exit",1,null],["close",1,null]]);
  }
  assert.equal(outputs.size,3);

  writeFileSync(join(dir,"denied.cjs"),deniedScript);
  const deniedExpected={syncError:"EACCES",asyncError:"EACCES",codeError:"EACCES",argsError:"EACCES"};
  const deniedActual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),join(dir,"denied.cjs"),join(dir,"app-denied")],dir);
  assert.deepEqual(deniedActual,deniedExpected);
  console.log(JSON.stringify({status:"PASS",programs:ref.length,denied:deniedActual.asyncError}));
}finally{rmSync(dir,{recursive:true,force:true})}
