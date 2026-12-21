// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-words-interop-"));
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
const CASES=[
  ['ctrl-left',{name:'left',ctrl:true}],
  ['ctrl-right',{name:'right',ctrl:true}],
  ['meta-backspace',{name:'backspace',meta:true}],
  ['ctrl-delete',{name:'delete',ctrl:true}],
  ['ctrl-backspace',{name:'backspace',ctrl:true}],
  ['meta-delete',{name:'delete',meta:true}],
  ['ctrl-h',{name:'h',ctrl:true}],
  ['ctrl-w',{name:'w',ctrl:true}],
  ['ctrl-k',{name:'k',ctrl:true}],
  ['ctrl-u',{name:'u',ctrl:true}],
];
const BASES=[
  ['punct','abc,def.ghi/jkl_mno-pqr'],
  ['spaces','abc   def  ghi'],
  ['surrogate','ab\u{1F600}cd\ud83d\ude00ef'],
];
for(const kind of ['readline','promises']){
  const mod=readlineModule(kind);
  const cases=[];
  process.env.TERM=TERM;
  for(const [baseName,text] of BASES){
    for(const [caseName,key] of CASES){
      for(const pos of [0,1,2,3,5,text.length]){
        const input=makeInput();
        const lines=[];
        const rl=mod.createInterface({input,terminal:true});
        rl.on('line',(line)=>{lines.push(line);});
        rl.write(text);
        const clamped=Math.max(0,Math.min(pos,text.length));
        for(let i=text.length;i>clamped;i--) rl.write('\x1b[D',{name:'left'});
        const before={line:rl.line,cursor:rl.cursor,getCursorPos:rl.getCursorPos()};
        rl.write(null,key);
        const after={line:rl.line,cursor:rl.cursor,getCursorPos:rl.getCursorPos()};
        cases.push({base:baseName,case:caseName,pos:clamped,before,after,lines});
        rl.close();
      }
    }
  }
  state[kind]={cases};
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
  const count=Object.values(actual).reduce((n:number,v)=>n+(v as {cases:unknown[]}).cases.length,0);
  console.log(JSON.stringify({status:"PASS",cases:count}));
}finally{rmSync(dir,{recursive:true,force:true})}
