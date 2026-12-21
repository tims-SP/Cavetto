// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-history-interop-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
process.env.TERM='xterm';
const {EventEmitter}=process.getBuiltinModule('events');
const mods=[['readline',process.getBuiltinModule('readline')],['promises',process.getBuiltinModule('readline/promises')]];
function makeInput(){
  const input=new EventEmitter();
  input.resume=function(){};
  input.pause=function(){};
  input.setRawMode=function(){return this;};
  input.isTTY=true;
  input.write=()=>true;
  return input;
}
function snapEventSafe(value){
  if(Array.isArray(value)) return value.slice();
  return value;
}
function probeOne(label,mod){
  const {createInterface}=mod;
  const out={};
  out.exports=Object.keys(mod).sort();
  function feed(name,text,options,extra){
    const input=makeInput();
    const lineSnaps=[];
    const historySnaps=[];
    const rl=createInterface({input,output:input,...options});
    rl.on('line',(line)=>{lineSnaps.push({line,history:snapEventSafe(rl.history),historyIndex:rl.historyIndex});});
    rl.on('history',(h)=>{historySnaps.push(snapEventSafe(h));});
    rl.on('close',()=>{});
    input.emit('data',Buffer.from(text));
    for(const c of (extra||[])) input.emit('keypress',c[0],c[1]);
    const snapshot={history:rl.history.slice(),historyIndex:rl.historyIndex,line:rl.line,lineSnaps,historySnaps};
    rl.close();
    out[name]=snapshot;
    return snapshot;
  }
  // terminal nonterminal basics
  feed('terminal.basic','foo\nbar\n',{terminal:true});
  feed('nonterminal.basic','foo\nbar\n',{terminal:false});
  feed('terminal.whitespace','  foo  \n\tbar\t\n',{terminal:true});
  feed('nonterminal.whitespace','  foo  \n\tbar\t\n',{terminal:false});
  feed('terminal.empty','\n\n',{terminal:true});
  feed('nonterminal.empty','\n\n',{terminal:false});
  // history size 0
  feed('terminal.size0','a\nb\n',{terminal:true,historySize:0});
  feed('nonterminal.size0','a\nb\n',{terminal:false,historySize:0});
  // history size 2
  feed('terminal.size2','line 1\nline 2\nline 3\n',{terminal:true,historySize:2});
  feed('nonterminal.size2','line 1\nline 2\nline 3\n',{terminal:false,historySize:2});
  feed('terminal.size2.nav','line 1\nline 2\nline 3\n',{terminal:true,historySize:2},[['.',{name:'up'}],['.',{name:'up'}],['.',{name:'up'}],['.',{name:'down'}]]);
  // duplicates true/false
  feed('dups.true','foo\nbar\nbaz\nbar\nbat\nbat\n',{terminal:true,removeHistoryDuplicates:true});
  feed('dups.false','foo\nbar\nbaz\nbar\nbat\nbat\n',{terminal:true,removeHistoryDuplicates:false});
  feed('dups.true.nav','foo\nbar\nbaz\nbar\nbat\nbat\n',{terminal:true,removeHistoryDuplicates:true},[['.',{name:'up'}],['.',{name:'up'}],['.',{name:'up'}],['.',{name:'up'}],['.',{name:'down'}],['.',{name:'n',ctrl:true}]]);
  feed('dups.false.nav','foo\nbar\nbaz\nbar\nbat\nbat\n',{terminal:true,removeHistoryDuplicates:false},[['.',{name:'up'}],['.',{name:'up'}],['.',{name:'up'}],['.',{name:'up'}],['.',{name:'down'}],['.',{name:'n',ctrl:true}]]);
  feed('nonterminal.dups.true','a\na\nb\n',{terminal:false,removeHistoryDuplicates:true});
  feed('nonterminal.dups.false','a\na\nb\n',{terminal:false,removeHistoryDuplicates:false});
  // initial array alias
  {
    const init=['init1','init2'];
    const input=makeInput();
    const lineSnaps=[];
    const historySnaps=[];
    const rl=createInterface({input,output:input,terminal:true,history:init,historySize:5});
    rl.on('line',(line)=>{lineSnaps.push({line,history:rl.history.slice()});});
    rl.on('history',(h)=>{historySnaps.push(h.slice());});
    const before=rl.history.slice();
    const sameRef=rl.history===init;
    input.emit('data',Buffer.from('new\n'));
    const after=rl.history.slice();
    const initAfter=init.slice();
    input.emit('keypress','.',{name:'up'});
    const nav={line:rl.line,historyIndex:rl.historyIndex,history:rl.history.slice()};
    const snap={before,sameRef,after,initAfter,nav,lineSnaps,historySnaps};
    rl.close();
    out['initial.alias']=snap;
  }
  // mutation in history listener must not alter processed line
  {
    const input=makeInput();
    const lineSnaps=[];
    const rl=createInterface({input,output:input,terminal:true});
    rl.on('history',(h)=>{h.shift();});
    rl.on('line',(line)=>{lineSnaps.push({line,history:rl.history.slice()});});
    rl.on('close',()=>{});
    input.emit('data',Buffer.from('foo\n'));
    const snap={history:rl.history.slice(),lineSnaps};
    rl.close();
    out['history.mutation']=snap;
  }
  // invalid options
  function errInfo(fn){
    try{fn();return {threw:false};}
    catch(e){return {threw:true,name:e?.name,code:e?.code,message:e?.message};}
  }
  {
    const input=makeInput();
    const invalid={};
    const badHistory=['not an array',123,123n,{},true,null];
    badHistory.forEach((history,i)=>{invalid['history'+i]=errInfo(()=>createInterface({input,history}));});
    const badSize=[-1,NaN];
    badSize.forEach((historySize,i)=>{invalid['historySizeRange'+i]=errInfo(()=>createInterface({input,historySize}));});
    const badType=['not a number',{},true,null];
    badType.forEach((historySize,i)=>{invalid['historySizeType'+i]=errInfo(()=>createInterface({input,historySize}));});
    out['invalid']=invalid;
  }
  return out;
}
const state={};
for(const [label,mod] of mods){
  state[label]=probeOne(label,mod);
}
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
