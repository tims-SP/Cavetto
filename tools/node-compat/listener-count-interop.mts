// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-listener-count-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {EventEmitter}=process.getBuiltinModule('events');
const state={};
const ee=new EventEmitter();
const sym=Symbol('s');
function fn(){}
function other(){}
ee.on('x',fn);ee.on('x',fn);ee.once('x',fn);ee.on('x',other);
ee.on(sym,fn);ee.once(sym,fn);
ee.on('y',fn);
ee.removeListener('y',fn);
state.symbol=[ee.listenerCount(sym),ee.listenerCount(sym,fn),ee.listenerCount(sym,other)];
state.duplicate=[ee.listenerCount('x'),ee.listenerCount('x',fn),ee.listenerCount('x',other)];
state.onceWrap=[ee.listenerCount('x',fn),ee.listenerCount('x',ee.listeners('x')[2]),ee.listenerCount('x',ee.rawListeners('x')[2])];
ee.removeListener('x',fn);
state.afterRemove=[ee.listenerCount('x'),ee.listenerCount('x',fn)];
ee.emit('x');
state.afterEmit=[ee.listenerCount('x'),ee.listenerCount('x',fn),ee.listenerCount('x',other)];
const ee2=new EventEmitter();
function w(){}
ee2.once('z',w);
const wrapped=ee2.rawListeners('z')[0];
state.onceOrig=[ee2.listenerCount('z'),ee2.listenerCount('z',w),ee2.listenerCount('z',wrapped)];
ee2.emit('z');
state.onceFired=[ee2.listenerCount('z'),ee2.listenerCount('z',w)];
state.unknown=[ee.listenerCount('nope'),ee.listenerCount('nope',fn)];
state.noListener=[ee.listenerCount(),ee.listenerCount(undefined),ee.listenerCount('x',undefined),ee.listenerCount('x',null)];
state.nonFunction=[ee.listenerCount('x',{}),ee.listenerCount('x','fn'),ee.listenerCount('x',123)];
const ee3=new EventEmitter();
ee3.on('single',fn);
state.single=[ee3.listenerCount('single'),ee3.listenerCount('single',fn),ee3.listenerCount('single',other)];
state.static=[typeof EventEmitter.listenerCount,EventEmitter.listenerCount(ee3,'single'),EventEmitter.listenerCount(ee3,'single',fn),EventEmitter.listenerCount(ee3,'none'),EventEmitter.listenerCount(ee3,'none',fn)];
state.staticNonFunction=[EventEmitter.listenerCount(ee3,'single',{}),EventEmitter.listenerCount(ee3,'single',null)];
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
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
