// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-event-limits-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const state={};
const events=process.getBuiltinModule('events');
const {EventEmitter,getMaxListeners,setMaxListeners}=events;
function observe(run){try{return {ok:run()}}catch(e){return {name:e.name,code:e.code,message:e.message}}}
const ee=new EventEmitter();
state.eeDefault=getMaxListeners(ee);
const et=new EventTarget();
state.etDefault=getMaxListeners(et);
const et2=new EventTarget();
const ac=new AbortController();
state.signalDefault=getMaxListeners(ac.signal);
setMaxListeners(7,et);
state.etAfterSet=getMaxListeners(et);
state.etOther=getMaxListeners(et2);
setMaxListeners(3,et);
state.etRepeat=getMaxListeners(et);
state.etOtherAfter=getMaxListeners(et2);
setMaxListeners(4,ee);
state.eeAfterSet=getMaxListeners(ee);
state.etUnaffected=getMaxListeners(et);
state.invalidCount=[observe(()=>setMaxListeners('1',et)),observe(()=>setMaxListeners(-1,et)),observe(()=>setMaxListeners(1.5,et)),observe(()=>setMaxListeners(NaN,et)),observe(()=>setMaxListeners(1))];
state.invalidTarget=[observe(()=>getMaxListeners(null)),observe(()=>getMaxListeners({})),observe(()=>setMaxListeners(2,{})),observe(()=>setMaxListeners(2,et,{}))];
state.mutationOrder=(()=>{const s=new EventTarget();const order=[];setMaxListeners(5,s);order.push(getMaxListeners(s));setMaxListeners(9,s);order.push(getMaxListeners(s));return order})();
const before=new EventTarget();
setMaxListeners(12);
const after=new EventTarget();
state.defaults=[getMaxListeners(before),getMaxListeners(after),getMaxListeners(ee),getMaxListeners(ac.signal)];
setMaxListeners(undefined,before);
setMaxListeners(6,ac.signal,ee);
state.changed=[getMaxListeners(before),getMaxListeners(after),getMaxListeners(ee),getMaxListeners(ac.signal)];
state.symbols=[before,after,ac.signal].map(t=>[t[events.kMaxEventTargetListeners],t[events.kMaxEventTargetListenersWarned]]);
state.moreErrors=[observe(()=>setMaxListeners(null,et)),observe(()=>getMaxListeners("bad")),observe(()=>setMaxListeners({},et))];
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
