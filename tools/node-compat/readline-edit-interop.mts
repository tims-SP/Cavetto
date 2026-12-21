// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-edit-interop-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {EventEmitter}=process.getBuiltinModule('events');
const {createInterface}=process.getBuiltinModule('readline');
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
  const rl=mod.createInterface({input,terminal:true});
  rl.on('line',(line)=>{lines.push(line);});
  function snap(label){
    states.push({label,line:rl.line,cursor:rl.cursor,getCursorPos:rl.getCursorPos()});
  }
  // begin/end
  snap('empty');
  rl.write('abc');
  snap('write-abc');
  rl.write('\x1b[H',{ctrl:true,name:'a'});
  snap('home');
  rl.write('\x1b[F',{ctrl:true,name:'e'});
  snap('end');
  // meta+b/f
  rl.write('\x1ba');
  snap('write-meta-a');
  rl.write('\x1b[H',{ctrl:true,name:'a'});
  rl.write('foo bar.hop/zoo');
  snap('write-foo-bar-hop-zoo');
  rl.write('\x1b[H',{ctrl:true,name:'a'});
  snap('home-2');
  const fwd=[1,4,7,8,11,12,15];
  for(const n of fwd){
    rl.write('\x1bf',{meta:true,name:'f'});
    snap('metaf-'+n);
  }
  const back=[12,11,8,7,4,0];
  for(const n of back){
    rl.write('\x1bb',{meta:true,name:'b'});
    snap('metab-'+n);
  }
  // meta+d
  rl.write('\x1b[H',{ctrl:true,name:'a'});
  snap('home-3');
  for(let i=0;i<7;i++){
    rl.write('\x1bd',{meta:true,name:'d'});
    snap('metad-'+i);
  }
  // ctrl+a/u/k
  rl.write('hello world');
  snap('write-hello-world');
  rl.write('\x01',{ctrl:true,name:'a'});
  snap('ctrl-a');
  rl.write('\x0b',{ctrl:true,name:'k'});
  snap('ctrl-k');
  rl.write('abc');
  snap('write-abc-2');
  rl.write('\x15',{ctrl:true,name:'u'});
  snap('ctrl-u');
  // left/right
  rl.write('abcd');
  snap('write-abcd');
  for(let i=0;i<3;i++){
    rl.write('\x1b[D',{name:'left'});
    snap('left-'+i);
  }
  for(let i=0;i<3;i++){
    rl.write('\x1b[C',{name:'right'});
    snap('right-'+i);
  }
  // backspace, delete
  rl.write('\x7f');
  snap('backspace');
  rl.write('\x1b[3~',{name:'delete'});
  snap('delete');
  // insertion at cursor incl split emoji width
  rl.write('a\u{1F600}b');
  snap('emoji');
  rl.write('\x1b[D',{name:'left'});
  snap('emoji-left');
  rl.write('X');
  snap('emoji-insert');
  rl.write('\x1b[D',{name:'left'});
  rl.write('\x1b[D',{name:'left'});
  snap('emoji-left-2');
  rl.write('\x1b[3~',{name:'delete'});
  snap('emoji-delete');
  // line event resets
  rl.write('\n');
  snap('newline-reset');
  // streamed keypress
  input.emit('data',Buffer.from('stream'));
  snap('stream-write');
  input.emit('data',Buffer.from('\x1b[D'));
  snap('stream-left');
  input.emit('data',Buffer.from('\x1b[3~'));
  snap('stream-delete');
  input.emit('data',Buffer.from('\n'));
  snap('stream-newline');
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
