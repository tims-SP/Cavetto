// Spec: docs/specs/node-compat.md
"use strict";
const {isMainThread,workerData,parentPort,Worker,SHARE_ENV}=require("worker_threads");
const {once}=require("events");
const assert=require("assert").strict;
const env=process.env;
assert.equal(SHARE_ENV,Symbol.for("nodejs.worker_threads.SHARE_ENV"));
function checkDescriptor() {
  assert.throws(()=>Object.defineProperty(env,"CAVETTO_BAD",{value:42}),{code:"ERR_INVALID_OBJECT_DEFINE_PROPERTY"});
}
if(!isMainThread) {
  checkDescriptor();
  if(workerData==="explicit") {
    assert.deepEqual(Object.entries(env).sort(),[["BOOL","true"],["EMPTY",""],["NONE","null"],["UNDEF","undefined"]]);
  } else if(workerData==="snapshot") {
    assert.equal(env.CAVETTO_SOURCE,"at-start");
    env.CAVETTO_LOCAL=5;
    assert.equal(env.CAVETTO_LOCAL,"5");
  } else if(workerData==="first") {
    Object.defineProperty(env,"CAVETTO_SOURCE",{value:42,writable:true,configurable:true,enumerable:true});
    delete env.CAVETTO_REMOVE;
    env.CAVETTO_READY="";
    parentPort.postMessage("ready");
    parentPort.once("message",()=>{
      assert.equal(env.CAVETTO_SOURCE,"second");
      assert.equal("CAVETTO_READY" in env,false);
      assert.equal(env.CAVETTO_UNICODE,"雪");
    });
  } else {
    assert.equal(workerData,"second");
    assert.equal(env.CAVETTO_SOURCE,"42");
    env.CAVETTO_SOURCE="second";
    delete env.CAVETTO_READY;
  }
} else {
  function finish(result) {
    const text=JSON.stringify(result);
    if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
    else console.log("result="+text);
  }
  async function run() {
    assert.throws(()=>new Worker(__filename,{env:42}),{code:"ERR_INVALID_ARG_TYPE",name:"TypeError"});
    const launch=(workerData,env)=>{
      const worker=new Worker(__filename,{workerData,env});
      return {worker,exit:once(worker,"exit")};
    };
    env.CAVETTO_SOURCE="at-start";
    const snap=launch("snapshot");
    env.CAVETTO_SOURCE="changed";
    assert.deepEqual(await snap.exit,[0]);
    assert.equal(env.CAVETTO_LOCAL,undefined);
    assert.deepEqual(await launch("explicit",{BOOL:true,NONE:null,UNDEF:undefined,EMPTY:""}).exit,[0]);
    env.CAVETTO_REMOVE="before";
    const {worker,exit}=launch("first",SHARE_ENV);
    try {
      assert.deepEqual(await once(worker,"message"),["ready"]);
      assert.equal(Object.hasOwn(env,"CAVETTO_REMOVE"),false);
      assert.ok(Object.keys(env).includes("CAVETTO_READY"));
      assert.equal(env.CAVETTO_READY,"");
      assert.deepEqual(Object.getOwnPropertyDescriptor(env,"CAVETTO_SOURCE"),{value:"42",enumerable:true,writable:true,configurable:true});
      assert.deepEqual(await launch("second",SHARE_ENV).exit,[0]);
      assert.equal(env.CAVETTO_SOURCE,"second");
      env.CAVETTO_UNICODE="雪";
      worker.postMessage("continue");
      assert.deepEqual(await exit,[0]);
      checkDescriptor();
      env.CAVETTO_SOURCE="at-start";
      assert.deepEqual(await launch("snapshot",null).exit,[0]);
      assert.equal(env.CAVETTO_LOCAL,undefined);
      return {status:"PASS",isolated:3,shared:2};
    } finally {await worker.terminate();}
  }
  run().then(finish,error=>{finish({status:"FAIL",error:String(error),stack:error.stack});process.exit(1);});
}
