// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-get-listeners-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {getEventListeners}=process.getBuiltinModule('events');
const state={};
const t=new EventTarget();
function fn(){}
t.addEventListener('tick',fn);
t.addEventListener('tick',fn);
const before=getEventListeners(t,'tick');
state.identity=before.length===1&&before[0]===fn;
state.count=before.length;
before.length=0;
state.copy=getEventListeners(t,'tick').length;
state.unknown=getEventListeners(t,'nope').length;
const invName=()=>{try{const r=getEventListeners(t,123);return Array.isArray(r)?'array':'other';}catch(e){return e.name+':'+e.code;}};
const invObj=()=>{let r;try{r=getEventListeners({get listeners(){throw Error('no');}},'tick');}catch(e){return e.name+':'+e.code;}return Array.isArray(r)?'array':'other';};
state.invalidName=invName();
state.invalidObject=invObj();
try { getEventListeners({},'tick');state.invalid="accepted"; }
catch(e){state.invalid={code:e.code,name:e.name,message:e.message}}
const handler={handleEvent(){}};
t.addEventListener("check",handler);
t.addEventListener("check",fn,{capture:true});
t.addEventListener("check",fn);
state.order=getEventListeners(t,"check").map(x=>x===handler?"object":x===fn?"fn":"unexpected");
t.removeEventListener("check",fn,{capture:true});
state.remaining=getEventListeners(t,"check").length;
let hits=0;
function onceFn(){hits++;}
t.addEventListener('once',onceFn,{once:true});
state.onceBefore=getEventListeners(t,'once').length;
t.dispatchEvent(new Event('once'));
t.dispatchEvent(new Event('once'));
state.onceHits=hits;
state.onceAfter=getEventListeners(t,'once').length;
t.removeEventListener('tick',fn);
state.afterRemove=getEventListeners(t,'tick').length;
const c=new AbortController();
function abFn(){}
c.signal.addEventListener('abort',abFn,{once:true});
state.abortBefore=getEventListeners(c.signal,'abort').length;
c.abort();
state.abortAfter=getEventListeners(c.signal,'abort').length;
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
  assert.equal(ref.identity,true);
  assert.equal(ref.invalid.code,"ERR_INVALID_ARG_TYPE");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
