// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-clear-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
(async()=>{
const {EventEmitter}=process.getBuiltinModule('events');
const rlModule=process.getBuiltinModule('readline');
const rlPromises=process.getBuiltinModule('readline/promises');
const stream=process.getBuiltinModule('stream');
const TERM='xterm';
process.env.TERM=TERM;
const log=[];
function makeOutput(){
  const out=new stream.Writable({write(chunk,enc,cb){log.push(['out',String(chunk)]);cb();}});
  out.isTTY=true; out.columns=80; out.rows=24;
  return out;
}
const out=makeOutput();
const input=new EventEmitter();
input.resume=function(){};input.pause=function(){};input.setEncoding=function(){};
function make(kind){
  return (kind==='promises'?rlPromises:rlModule).createInterface({input,output:out,terminal:true,prompt:'P> '});
}
async function runCase(kind){
  const rl=make(kind);
  const events=[];
  rl.on('line',l=>events.push(['line',l]));
  rl.on('close',()=>events.push(['close']));
  const before={prompt:rl.getPrompt(),line:rl.line,cursor:rl.cursor};
  rl.setPrompt('Q> ');
  const changed={prompt:rl.getPrompt()};
  rl.prompt();
  const afterPrompt={prompt:rl.getPrompt()};
  let answerSync='unset';
  const p=kind==='promises'?rl.question('Say? '):rl.question('Say? ',(ans)=>{answerSync='got:'+ans;events.push(['cb',ans]);});
  const afterQuestion={prompt:rl.getPrompt(),line:rl.line};
  rl.write('answer\n');
  const afterWrite={answerSync,prompt:rl.getPrompt(),line:rl.line,cursor:rl.cursor};
  const awaited=await p;
  const settledSync='got:'+awaited;
  rl.write('a\n\nb\r\nc\n');
  rl.close();
  const closed={prompt:rl.getPrompt()};
  return {before,changed,afterPrompt,afterQuestion,afterWrite,answerSync,settledSync,closed,events};
}
const result={};
for(const kind of ['readline','promises']){
  result[kind]=await runCase(kind);
}
function makeInput(){
  const input=new EventEmitter();
  input.resume=function(){};
  input.pause=function(){};
  input.setEncoding=function(){};
  input.isTTY=true;
  input.columns=80;input.rows=24;
  return input;
}
const clear=[];
const BASES=[
  ['empty',''],
  ['word','hello'],
  ['multi','hello world'],
];
for(const kind of ['readline','promises']){
  const mod=kind==='promises'?rlPromises:process.getBuiltinModule('readline');
  process.env.TERM='xterm';
  for(const [baseName,text] of BASES){
    for(const pos of new Set([0,Math.floor(text.length/2),text.length])){
      const input=makeInput();
      const outputs=[];
      const lines=[];
      const output=new stream.Writable({write(chunk,enc,cb){ outputs.push(String(chunk)); cb(); }});
      const rl=mod.createInterface({input,output,terminal:true});
      rl.on('line',(line)=>{lines.push(line);});
      if(text) rl.write(text);
      const clamped=Math.max(0,Math.min(pos,text.length));
      for(let i=text.length;i>clamped;i--) rl.write('\x1b[D',{name:'left'});
      rl.clearLine();
      const afterClear={line:rl.line,cursor:rl.cursor};
      rl.write('x');
      rl.write(null,{name:'left'});
      rl.write('y');
      const afterWrite={line:rl.line,cursor:rl.cursor};
      rl.write(null,{name:'up'});
      rl.write(null,{name:'down'});
      const history=typeof rl.history==='object'?Array.from(rl.history):[];
      let closed=false;
      rl.on('close',()=>{closed=true;});
      rl.close();
      clear.push({kind,base:baseName,pos,afterClear,afterWrite,history,outputs,lines,closed});
    }
  }
  const reader=mod.createInterface({input:makeInput(),terminal:false});
  reader.write('abc');
  reader.clearLine();
  clear.push({kind,nonterminal:true,line:reader.line,cursor:reader.cursor});
  reader.close();
}
const state={result,log,clear};
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);
})();`;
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
  const count=actual.clear.length+Object.keys(actual.result).length;
  console.log(JSON.stringify({status:"PASS",cases:count}));
}finally{rmSync(dir,{recursive:true,force:true})}
