// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-lines-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {EventEmitter}=process.getBuiltinModule('events');
const {createInterface}=process.getBuiltinModule('readline');
const terms=['dumb','xterm'];
function session(chunks,options,term){
  process.env.TERM=term;
  const input=new EventEmitter();
  input.resume=function(){};
  input.pause=function(){};
  const lines=[];
  const rl=createInterface({input,...options});
  rl.on('line',(line)=>lines.push(line));
  rl.on('close',()=>{});
  for(const chunk of chunks) input.emit('data',chunk);
  input.emit('end');
  return lines;
}
const state={};
for(const term of terms){
  state[term+'.ascii']=session([Buffer.from('a\nb\r\nc\rd')],{},term);
  state[term+'.trailing']=session([Buffer.from('a\n\nb\r\n\r\nc\r\r')],{},term);
  state[term+'.unicode']=session([Buffer.from('a\u2028b\u2028'),Buffer.from('c\u2029d\u2029')],{},term);
  state[term+'.nonbreak']=session([Buffer.from('a\u0085b')],{},term);
  state[term+'.splitUtf8']=session([Buffer.from([0x61,0xe2]),Buffer.from([0x80]),Buffer.from([0xa8,0x62,0x0a,0x63])],{},term);
  state[term+'.terminalUnicode']=session([Buffer.from('a\u2028b\u2029z\r')],{terminal:true},term);
  state[term+'.terminal']=session([Buffer.from('a\r\n')],{terminal:true},term);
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
