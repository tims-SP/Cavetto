// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-options-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {PassThrough}=process.getBuiltinModule('stream');
const {createInterface}=process.getBuiltinModule('readline');
function attempt(fn){
  try{const value=fn();return {ok:true,value};}
  catch(error){return {ok:false,name:error.name,code:error.code,message:error.message};}
}
function make(){
  const input=new PassThrough();
  const output=new PassThrough();
  output.resume();
  return {input,output};
}
function probeOptions(options){
  return attempt(()=>{
    const {input,output}=make();
    const rl=createInterface({input,output,...options});
    rl.close();
    return null;
  });
}
const state={};
for(const value of [null,[],{},true,-1,NaN,1.2,Infinity,'abc',0]){
  const label=typeof value === "number" ? String(value) : JSON.stringify(value);
  state['completer.'+label]=probeOptions({completer:value});
  state['tabSize.'+label]=probeOptions({tabSize:value});
}
state['completer.fn']=probeOptions({completer:()=>[[],'']});
state['completer.str']=probeOptions({completer:'abc'});
state['tabSize.1']=probeOptions({tabSize:1});
state['tabSize.8']=probeOptions({tabSize:8});
state['tabSize.4294967295']=probeOptions({tabSize:4294967295});
state['tabSize.4294967296']=probeOptions({tabSize:4294967296});
state['tabSize.-0']=probeOptions({tabSize:-0});
function defaults(options){
  const {input,output}=make();
  const rl=createInterface({input,output,...options});
  const result={
    crlfDelay:rl.crlfDelay,
    tabSize:rl.tabSize,
    terminal:rl.terminal,
    hasTerminal:Object.hasOwn(rl,'terminal'),
    hasCrlfDelay:Object.hasOwn(rl,'crlfDelay'),
    hasTabSize:Object.hasOwn(rl,'tabSize'),
  };
  rl.close();
  return result;
}
state['defaults.plain']=defaults({});
state['defaults.crlfDelay']=defaults({crlfDelay:77});
state['defaults.crlfDelayNaN']=defaults({crlfDelay:NaN});
state['defaults.tabSize']=defaults({tabSize:4});
state['defaults.terminalTrue']=defaults({terminal:true});
state['defaults.terminalFalse']=defaults({terminal:false});
function infer(writableValue){
  const {input}=make();
  const output=new PassThrough();
  output.resume();
  if(writableValue!==undefined) output.isTTY=writableValue;
  const rl=createInterface({input,output});
  const result={terminal:rl.terminal,hasTerminal:Object.hasOwn(rl,'terminal')};
  rl.close();
  return result;
}
state['infer.undefined']=infer(undefined);
state['infer.true']=infer(true);
state['infer.false']=infer(false);
state['infer.1']=infer(1);
function positional(inputTTY,options){
  const input=new PassThrough();
  const output=new PassThrough();
  output.resume();
  input.isTTY=inputTTY;
  const rl=createInterface(input,output,undefined,options);
  const result={terminal:rl.terminal,hasTerminal:Object.hasOwn(rl,'terminal'),crlfDelay:rl.crlfDelay,tabSize:rl.tabSize};
  rl.close();
  return result;
}
state['positional.ttys']=positional(true,true);
state['positional.ttysFalse']=positional(true,false);
state['positional.ttysUndefined']=positional(true,undefined);
state['positional.noTTY']=positional(false,true);
state['positional.terminalTrue']=positional(false,{terminal:true});
state['positional.terminalFalse']=positional(true,{terminal:false});
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{[^\r\n]*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
