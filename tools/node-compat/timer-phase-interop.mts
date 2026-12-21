// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"timer-phase-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
function emit(state){
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
}

async function run(){
  const state={microtasks:null,nested:null,timeouts:null};
  state.timeouts=await new Promise(done=>{
    const log=[];
    setTimeout(()=>{
      log.push("timer");
      Promise.resolve().then(()=>{
        log.push("promise");
        clearTimeout(cancel);
        process.nextTick(()=>log.push("tick"));
      });
    },1);
    const cancel=setTimeout(()=>log.push("cancelled"),1);
    setTimeout(()=>{log.push("survivor");done(log.slice());},1);
  });

  // Microtask checkpoints between successive setImmediate callbacks:
  // a Promise reaction cancels one pending immediate and schedules a nextTick.
  state.microtasks=await new Promise(done=>{
    const log=[];
    setImmediate(()=>{
      log.push("first");
      Promise.resolve().then(()=>{
        log.push("promise");
        clearImmediate(cancel);
        process.nextTick(()=>log.push("tick"));
      });
    });
    const cancel=setImmediate(()=>log.push("cancelled"));
    setImmediate(()=>{
      log.push("survivor");
      Promise.resolve().then(()=>log.push("late-promise"));
      process.nextTick(()=>log.push("late-tick"));
    });
    setImmediate(()=>{
      log.push("last");
      done(log.slice());
    });
  });

  // Nested scheduling: an immediate schedules another immediate, with at
  // least one surviving immediate from the original turn.
  state.nested=await new Promise(done=>{
    const log=[];
    setImmediate(()=>{
      log.push("outer");
      setImmediate(()=>{
        log.push("inner");
        process.nextTick(()=>log.push("inner-tick"));
        Promise.resolve().then(()=>log.push("inner-promise"));
      });
    });
    setImmediate(()=>{
      log.push("survivor");
      setImmediate(()=>{
        log.push("survivor-inner");
        done(log.slice());
      });
    });
    setImmediate(()=>log.push("first-last"));
    setImmediate(()=>log.push("last"));
  });

  emit(state);
}
run().catch(err=>emit({error:String(err)}));`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1"}});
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
  // Microtask checkpoint: the promise reaction runs at the end of the first
  // immediate's turn, cancels the middle immediate, and queues a nextTick
  // that drains before the surviving immediate runs.
  assert.deepEqual(ref.timeouts,["timer","promise","tick","survivor"]);
  assert.deepEqual(ref.microtasks,["first","promise","tick","survivor","late-tick","late-promise","last"]);
  // Nested scheduling: the inner immediate scheduled from an earlier
  // immediate arrives after the surviving immediates of the original turn.
  assert.deepEqual(ref.nested,["outer","survivor","first-last","last","inner","inner-tick","inner-promise","survivor-inner"]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",timeouts:ref.timeouts,microtasks:ref.microtasks,nested:ref.nested}));
}finally{rmSync(dir,{recursive:true,force:true})}

