// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-tracing-channel-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const dc=process.getBuiltinModule("diagnostics_channel");
const {AsyncLocalStorage}=process.getBuiltinModule("async_hooks");
const state={};
function obs(fn){try{return{ok:fn()}}catch(e){return{name:e.name,code:e.code,message:e.message}}}
const ch=dc.channel("probe");
const store=new AsyncLocalStorage();

ch.bindStore(store, m=>{ return {w:m}; });
ch.bindStore(store, m=>m+":second");
const seen=[];
ch.subscribe(m=>{ seen.push([m, store.getStore()===undefined?null:store.getStore()]); });
state.syncStore=obs(()=>ch.runStores("a",()=>store.getStore()));
state.nestedStore=obs(()=>ch.runStores("b",()=>ch.runStores("c",()=>store.getStore())));
state.afterRun=store.getStore()===undefined?"undef":store.getStore();
state.seen=seen;
state.hasSub=ch.hasSubscribers;
state.unbind=obs(()=>ch.unbindStore(store));
state.unbindAgain=obs(()=>ch.unbindStore(store));
state.hasSubAfter=ch.hasSubscribers;
const multi=dc.channel("multi");
const inner=new AsyncLocalStorage(),outer=new AsyncLocalStorage();
const order=[];
multi.bindStore(inner,()=>{order.push(["inner",outer.getStore()]);return "a"});
multi.bindStore(outer,()=>{order.push(["outer",inner.getStore()]);return "b"});
multi.subscribe(()=>order.push(["notify",inner.getStore(),outer.getStore()]));
multi.runStores("test",()=>order.push(["body",inner.getStore(),outer.getStore()]));
order.push(["after",inner.getStore(),outer.getStore()]);
state.order=order;
const tc=dc.tracingChannel("tp");
const ctx={};
const events=[];
const handlers={
  start(c){events.push(["start",c===ctx])},
  end(c){events.push(["end",c===ctx,c.result])},
  asyncStart(c){events.push(["asyncStart",c===ctx])},
  asyncEnd(c){events.push(["asyncEnd",c===ctx])},
  error(c){events.push(["error",c===ctx,c.error&&c.error.message])},
};
tc.subscribe(handlers);
state.traceSync=obs(()=>tc.traceSync((a,b)=>a+b, ctx, null, 2, 3));
state.events=events.slice();
state.traceSyncErr=obs(()=>{tc.traceSync(()=>{throw new Error("boom")},{});});
state.tcSubscribed=tc.hasSubscribers;
state.tcUnsub=tc.unsubscribe(handlers);
state.tcHasAfter=tc.hasSubscribers;
const c2={};
state.receiver=tc.traceSync(function(){return this},c2,"RECV");
state.mutated=Object.hasOwn(c2,"result");
const c3={};
const ret=tc.traceSync(()=>7,c3);
state.ret=ret;
const storeCtx={foo:"bar"};
const startStore=new AsyncLocalStorage();
const stc=dc.tracingChannel("stc");
stc.start.bindStore(startStore, ()=>storeCtx);
state.storeTrace=obs(()=>stc.traceSync(()=>startStore.getStore()===storeCtx));
state.storeAfter=startStore.getStore()===undefined?"undef":startStore.getStore();
state.args={
  tc0:obs(()=>dc.tracingChannel(0)),
  tcIncomplete:obs(()=>dc.tracingChannel({start:ch})),
  tcEmpty:obs(()=>dc.tracingChannel({})),
  tcStr:obs(()=>dc.tracingChannel({start:""})),
  tcNum:obs(()=>dc.tracingChannel({start:1})),
  tcUndef:obs(()=>dc.tracingChannel(undefined)),
  chNum:obs(()=>dc.channel(1)),
  subBad:obs(()=>dc.channel("q").subscribe(1)),
};
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
if(typeof cavettoEmit==="function"){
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
  console.log(JSON.stringify({status:"PASS",steps:ref.events.length,args:Object.keys(ref.args).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
