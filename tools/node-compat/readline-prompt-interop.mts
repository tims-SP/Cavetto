// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-prompt-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {PassThrough}=process.getBuiltinModule('stream');
const {createInterface}=process.getBuiltinModule('readline');
(async()=>{
const state={};
process.env.TERM='xterm';
const tick=()=>new Promise(resolve=>setImmediate(resolve));
function make(opts={}){
  const input=new PassThrough(),output=new PassThrough();
  let out='';
  output.on('data',c=>out+=c);
  const rl=createInterface({input,output,terminal:true,prompt:'',...opts});
  return {input,output,rl,get out(){return out},clear(){out=''}};
}
async function collect(fn){
  const t=make();
  const result=await fn(t);
  await tick();
  t.rl.close();
  await tick();
  return {out:t.out,result};
}
{
  // setPrompt/getPrompt, including unicode prompt.
  const t=make();
  state.promptInitial=t.rl.getPrompt();
  t.rl.setPrompt('> ');
  state.promptSet=t.rl.getPrompt();
  t.rl.prompt();
  await tick();
  state.promptOutput=t.out;
  t.clear();
  t.rl.setPrompt('丁\u0301> ');
  state.promptUnicode=t.rl.getPrompt();
  t.rl.prompt();
  await tick();
  state.promptUnicodeOutput=t.out;
  t.rl.close();
  await tick();
}
{
  // prompt() moves cursor to start when input already present.
  const t=make();
  t.rl.setPrompt('P> ');
  t.rl.write('abc');
  await tick();
  state.writeOutput=t.out;
  t.clear();
  t.rl.prompt();
  await tick();
  state.promptAfterWrite=t.out;
  t.rl.close();
  await tick();
}
{
  // prompt(preserveCursor) preserves cursor after partial input.
  const t=make();
  t.rl.setPrompt('P> ');
  t.rl.write('abc');
  t.rl.write(null,{ctrl:true,name:'b'});
  t.rl.write(null,{ctrl:true,name:'b'});
  await tick();
  t.clear();
  t.rl.prompt(true);
  await tick();
  state.presetCursorOutput=t.out;
  t.clear();
  t.rl.write('X');
  await tick();
  state.preserveInsert=t.out;
  t.rl.close();
  await tick();
}
{
  // Middle insertion with moving left with ctrl+b.
  const t=make();
  t.rl.setPrompt('M> ');
  t.rl.write('ac');
  await tick();
  t.rl.write(null,{ctrl:true,name:'b'});
  await tick();
  t.rl.write('b');
  await tick();
  state.middleInsert=t.out;
  t.rl.close();
  await tick();
}
{
  // rxplicit finite columns.
  const input=new PassThrough(),output=new PassThrough();
  let out='';
  output.columns=80;
  output.on('data',c=>out+=c);
  const rl=createInterface({input,output,terminal:true,prompt:'C> '});
  rl.prompt();
  await tick();
  state.columns={
    cols:output.columns,
    out,
    cursor:rl.getCursorPos()
  };
  rl.close();
  await tick();
}
{
  // nonterminal: no cursor movement writes.
  const input=new PassThrough(),output=new PassThrough();
  let out='';
  output.on('data',c=>out+=c);
  const rl=createInterface({input,output,terminal:false,prompt:'N> '});
  rl.setPrompt('N> ');
  rl.prompt();
  await tick();
  rl.write('abc');
  rl.prompt(true);
  await tick();
  state.nonterminal={
    cols:output.columns,
    out
  };
  rl.close();
  await tick();
}
{
  // no-output: prompt with empty prompt and immediate close.
  const t=make();
  t.rl.setPrompt('');
  t.rl.prompt();
  await tick();
  state.noOutput=t.out;
  t.rl.close();
  await tick();
}
{
  // pause/resume around prompt.
  const t=make();
  t.rl.setPrompt('R> ');
  t.rl.pause();
  t.rl.prompt();
  await tick();
  state.pausedPrompt=t.out;
  t.clear();
  t.rl.resume();
  t.rl.prompt();
  await tick();
  state.resumedPrompt=t.out;
  t.rl.close();
  await tick();
}
{
  // order: write then prompt then write.
  const t=make();
  t.rl.setPrompt('O> ');
  t.rl.write('one');
  t.rl.prompt();
  t.rl.write('two');
  await tick();
  state.order=t.out;
  t.rl.close();
  await tick();
}
{
  // error path: invalid prompt set with bad type code only.
  try{
    const t=make();
    t.rl.setPrompt(1);
  }catch(error){
    state.setPromptError={code:error.code};
  }
  try{
    const t=make();
    createInterface({input:new PassThrough(),output:new PassThrough(),terminal:true,prompt:{}});
  }catch(error){
    state.createPromptError={code:error.code};
  }
}
{
  // pause/resume with output ordering.
  const t=make();
  const order=[];
  t.output.on('data',c=>order.push(String(c)));
  t.rl.setPrompt('Q> ');
  t.rl.prompt();
  await tick();
  t.rl.pause();
  t.rl.pause();
  t.rl.resume();
  t.rl.resume();
  t.rl.prompt();
  await tick();
  state.pauseResume={out:t.out,order};
  t.rl.close();
  await tick();
}
{
  const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
  if(typeof cavettoEmit==='function'){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
}
})();
`;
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
