// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-timer-refresh-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const {setTimeout:nodeSetTimeout,setInterval:nodeSetInterval}=process.getBuiltinModule('timers');

function emit(state){
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
}

async function run(){
  const state={order:[],loops:0,interval:{ticks:0,order:[]}};

  for(let i=0;i<10;i++){
    const log=[];
    await new Promise(done=>{
      const first=nodeSetTimeout(()=>{log.push("first");done();},2);
      nodeSetTimeout(()=>{log.push("second");clearTimeout(third);},2);
      const third=nodeSetTimeout(()=>log.push("third"),2);
      const id=+first;
      const unrefState=first.unref().hasRef();
      const refreshed=first.refresh();
      state.order.push({log,identity:refreshed===first,id:+refreshed===id,
        unrefState,afterRefresh:first.hasRef(),refState:first.ref().hasRef()});
    });
    state.loops++;
  }
  await new Promise(done=>{
    const iv=nodeSetInterval(()=>{
      state.interval.order.push("tick");
      if(++state.interval.ticks===2){clearInterval(iv);done();}
    },2);
    nodeSetTimeout(()=>state.interval.order.push("timeout"),2);
    const id=+iv;
    state.interval.identity=iv.refresh()===iv && +iv===id;
  });
  state.interleavings=[];
  for(let round=0;round<20;round++){
    state.interleavings.push(await new Promise(done=>{
      const log=[];
      for(const [i,d] of [1,1.8,1.1,1].entries())nodeSetTimeout(()=>{log.push(i);},d);
      nodeSetTimeout(()=>done(log.slice()),2);
    }));
  }
  emit(state);
}
run().catch(err=>emit({error:String(err)}));`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}

try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.equal(ref.loops,10);
  for(const record of ref.order) assert.deepEqual(record,{log:["second","first"],identity:true,id:true,unrefState:false,afterRefresh:false,refState:true});
  assert.deepEqual(ref.interval,{ticks:2,order:["timeout","tick","tick"],identity:true});
  for(const order of ref.interleavings) assert.deepEqual(order,[0,1,2,3]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",loops:ref.loops,intervalTicks:ref.interval.ticks}));
}finally{rmSync(dir,{recursive:true,force:true})}
