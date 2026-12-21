// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-navigation-interop-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
process.env.TERM='xterm';
const {PassThrough}=process.getBuiltinModule('stream');
const mods=[['readline',process.getBuiltinModule('readline')],['promises',process.getBuiltinModule('readline/promises')]];
function makeInput(){
  const input=new PassThrough();
  input.isTTY=true;
  input.setRawMode=function(){return this;};
  return input;
}
function write(input,text){
  input.write(Buffer.from(text));
}
function probeOne(mod){
  const {createInterface}=mod;
  const out={};
  out.exports=Object.keys(mod).sort();
  function feed(name,options,steps){
    const input=makeInput();
    const events=[];
    const snapshots=[];
    const rl=createInterface({input,output:new PassThrough(),terminal:true,...options});
    rl.on('line',(line)=>{events.push({type:'line',line});});
    rl.on('history',(h)=>{events.push({type:'history',history:h.slice()});});
    rl.on('close',()=>{events.push({type:'close'});});
    rl.on('SIGINT',()=>{events.push({type:'SIGINT'});});
    for(const step of steps){
      if(typeof step==='string') write(input,step);
      else if('write' in step) {rl.write(step.write);}
      snapshots.push({line:rl.line,cursor:rl.cursor,historyIndex:rl.historyIndex,history:rl.history.slice(),getCursorPos:rl.getCursorPos()});
    }
    const snapshot={events,snapshots,line:rl.line,cursor:rl.cursor,history:rl.history.slice(),historyIndex:rl.historyIndex};
    rl.close();
    out[name]=snapshot;
    return snapshot;
  }
  // arrows and basic editing
  feed('terminal.arrows',{},[
    'ab', '\x1b[D', '\x1b[D', '\x1b[C', 'c', '\x1b[C',
    '\x7f', '\x1b[3~', '\n'
  ]);
  // ctrl+a / ctrl+e
  feed('terminal.ctrl-ae',{},[
    'hello world', '\x01', 'X', '\x05', 'Y', '\x01', '\x0b', 'abc', '\x15', '\n'
  ]);
  // backspace variants
  feed('terminal.backspace',{},[
    'abcde', '\x7f', '\x7f', '\x1b[D', '\x1b[D', '\x7f', '\n'
  ]);
  // prefix history navigation up/down
  feed('terminal.history-updown',{},[
    'alpha\n', 'beta\n', 'alpha gamma\n',
    'al', '\x1b[A', '\x1b[A', '\x1b[A', '\x1b[B', '\x1b[B', '\x1b[B',
    '\n'
  ]);
  // prefix history with ctrl+a/ctrl+e before nav
  feed('terminal.history-ctrl',{},[
    'one two\n', 'one three\n', 'one four\n',
    'on', '\x01', '\x05', '\x1b[A', '\x1b[A', '\x1b[B', '\n'
  ]);
  // prefix history with backspace editing then nav
  feed('terminal.history-edit',{},[
    'foo bar\n', 'foo baz\n', 'foo qux\n',
    'foo', '\x7f', '\x7f', 'fo', '\x1b[A', '\x1b[A', '\x1b[B', '\n'
  ]);
  // history size and duplicates during navigation
  feed('terminal.history-size2',{historySize:2},[
    'l1\n', 'l2\n', 'l3\n',
    '\x1b[A', '\x1b[A', '\x1b[A', '\x1b[B', '\x1b[B', '\n'
  ]);
  feed('terminal.history-dups',{removeHistoryDuplicates:true},[
    'dup\n', 'other\n', 'dup\n',
    'du', '\x1b[A', '\x1b[A', '\x1b[B', '\n'
  ]);
  feed('terminal.history-dups-false',{removeHistoryDuplicates:false},[
    'dup\n', 'other\n', 'dup\n',
    'du', '\x1b[A', '\x1b[A', '\x1b[A', '\x1b[B', '\n'
  ]);
  // initial history array
  feed('terminal.initial-history',{history:['seed one','seed two']},[
    'se', '\x1b[A', '\x1b[A', '\x1b[B', '\n'
  ]);
  // keypress events via write({ctrl,name}) path
  feed('terminal.write-escapes',{},[
    {write:'abc'}, {write:'\x1b[D'}, {write:'\x1b[D'}, {write:'\x01'}, {write:'X'},
    {write:'\x05'}, {write:'Y'}, {write:'\x7f'}, {write:'\x1b[3~'}, {write:'\n'}
  ]);
  return out;
}
const state={};
for(const [label,mod] of mods){
  state[label]=probeOne(mod);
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
