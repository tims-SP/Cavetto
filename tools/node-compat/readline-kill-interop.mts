// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-kill-interop-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {EventEmitter}=process.getBuiltinModule('events');
const readlinePromises=process.getBuiltinModule('readline/promises');
const TERM='xterm';
const state={};
function makeInput(){
  const input=new EventEmitter();
  input.resume=function(){};
  input.pause=function(){};
  input.setEncoding=function(){};
  return input;
}
function readlineModule(kind){
  return kind==='promises'?readlinePromises:process.getBuiltinModule('readline');
}
for(const kind of ['readline','promises']){
  const mod=readlineModule(kind);
  const states=[];
  const lines=[];
  const input=makeInput();
  process.env.TERM=TERM;
  const rl=mod.createInterface({input,terminal:true,prompt:''});
  rl.on('line',(line)=>{lines.push(line);});
  function snap(label){
    states.push({label,line:rl.line,cursor:rl.cursor,getCursorPos:rl.getCursorPos()});
  }
  function key(sequence,opts){input.emit('keypress',sequence,opts);}
  function ctrl(name){key('.',{ctrl:true,name});}
  function meta(name){key('.',{meta:true,name});}
  // ctrl+shift+delete then ctrl+y
  input.emit('data','the quick brown fox');
  snap('write-fox');
  ctrl('a');
  snap('a');
  ctrl('f');
  snap('f');
  key('.',{ctrl:true,shift:true,name:'delete'});
  snap('ctrl-shift-delete');
  ctrl('y');
  snap('ctrl-y');
  // ctrl+k then ctrl+y
  input.emit('data','\n');
  snap('newline-1');
  input.emit('data','alpha beta gamma');
  snap('write-gamma');
  ctrl('a');
  ctrl('f');
  snap('before-ctrl-k');
  ctrl('k');
  snap('ctrl-k');
  ctrl('y');
  snap('ctrl-k-y');
  // meta+y yank-pop
  input.emit('data','\n');
  snap('newline-2');
  input.emit('data','the quick brown fox');
  snap('write-2');
  ctrl('a');
  ctrl('f');
  key('.',{ctrl:true,shift:true,name:'delete'});
  snap('cs-del-2');
  ctrl('y');
  snap('yank-2');
  ctrl('a');
  ctrl('f');ctrl('f');ctrl('f');ctrl('f');
  snap('fwd-4');
  key('.',{ctrl:true,shift:true,name:'delete'});
  snap('cs-del-3');
  ctrl('a');
  snap('a-3');
  ctrl('y');
  snap('yank-3');
  meta('y');
  snap('meta-y');
  // two undo and redo via sequence with no key.name
  input.emit('data','\n');
  snap('newline-3');
  input.emit('data','the quick brown fox');
  snap('write-3');
  for(let i=0;i<4;i++) ctrl('b');
  key(',',{ctrl:true,shift:false,name:'k'});
  snap('kill-1');
  for(let i=0;i<4;i++) ctrl('b');
  key(',',{ctrl:true,shift:false,name:'k'});
  snap('kill-2');
  input.emit('keypress',',',{sequence:'\x1F'});
  snap('undo-1');
  input.emit('keypress',',',{sequence:'\x1F'});
  snap('undo-2');
  input.emit('keypress',',',{sequence:'\x1E'});
  snap('redo-1');
  input.emit('keypress',',',{sequence:'\x1E'});
  snap('redo-2');
  // ctrl+l
  input.emit('data','\n');
  snap('newline-4');
  input.emit('data','line 1\nline 2\nline 3');
  snap('multiline');
  ctrl('l');
  snap('ctrl-l');
  // navigation
  input.emit('keypress',',',{name:'left'});
  snap('left-1');
  input.emit('keypress',',',{name:'right'});
  snap('right-1');
  input.emit('keypress',',',{name:'home'});
  snap('home');
  input.emit('keypress',',',{name:'end'});
  snap('end');
  input.emit('data','\n');
  snap('newline-5');
  input.emit('end');
  snap('ended');
  state[kind]={states,lines};
}
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1"}});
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
