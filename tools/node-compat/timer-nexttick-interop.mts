// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-timer-nexttick-"));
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
  const state={timeouts:null,immediates:null,interval:null};

  state.timeouts=await new Promise(done=>{
    const log=[];
    setTimeout(()=>{
      log.push("first");
      process.nextTick(()=>{
        log.push("tick");
        clearTimeout(t2);
        process.nextTick(()=>{
          log.push("nested");
          clearTimeout(t3);
        });
      });
    },0);
    const t2=setTimeout(()=>log.push("second"),0);
    const t3=setTimeout(()=>log.push("third"),0);
    setTimeout(()=>{log.push("last");done(log.slice());},0);
  });

  state.immediates=await new Promise(done=>{
    const log=[];
    setImmediate(()=>{
      log.push("first");
      process.nextTick(()=>{
        log.push("tick");
        clearImmediate(i2);
        process.nextTick(()=>{
          log.push("nested");
          clearImmediate(i3);
        });
      });
    });
    const i2=setImmediate(()=>log.push("second"));
    const i3=setImmediate(()=>log.push("third"));
    setImmediate(()=>{log.push("last");done(log.slice());});
  });

  state.interval=await new Promise(done=>{
    const log=[];
    const iv=setInterval(()=>{
      log.push("first");
      clearInterval(iv);
      process.nextTick(()=>{
        log.push("tick");
        process.nextTick(()=>log.push("nested"));
      });
      setImmediate(()=>{log.push("third");done(log.slice());});
    },0);
  });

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
  const expected=["first","tick","nested","last"];
  assert.deepEqual(ref.timeouts,expected);
  assert.deepEqual(ref.immediates,expected);
  assert.deepEqual(ref.interval,["first","tick","nested","third"]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",timeouts:ref.timeouts,immediates:ref.immediates,interval:ref.interval}));
}finally{rmSync(dir,{recursive:true,force:true})}
