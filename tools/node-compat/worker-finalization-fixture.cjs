// Spec: docs/specs/node-compat.md
"use strict";
const assert=require("assert").strict;
const {Worker,parentPort,isMainThread}=require("worker_threads");
const target={owner:isMainThread?"main":"worker"};
const events=[];
function record(value,event) {
  assert.equal(value,target);
  events.push([value.owner,event]);
}
const api=process.finalization;
api.registerBeforeExit(target,record);
api.register(target,record);
if(isMainThread) {
  const worker=new Worker(__filename);
  worker.on("message",message=>events.push(...message));
  worker.on("exit",code=>{
    assert.equal(code,0);
    assert.deepEqual(events,[["worker","beforeExit"],["worker","exit"]]);
    api.unregister(target);
    assert.equal(process.listenerCount("beforeExit"),0);
    const result=JSON.stringify({status:"PASS",events});
    if(typeof cavettoEmit==="function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",result],["insert",1,2,null]]));
    } else console.log("result="+result);
  });
} else {
  process.on("exit",()=>{
    assert.equal(target.owner,"worker");
    parentPort.postMessage(events);
  });
}
