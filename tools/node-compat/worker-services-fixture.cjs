// Spec: docs/specs/node-compat.md
// Run as an ordinary Node entry and as a packaged Cavetto app/worker pair.
"use strict";
const assert=require("assert").strict;
const {once}=require("events");
const {Worker,parentPort,isMainThread,BroadcastChannel,locks,postMessageToThread}=require("worker_threads");
const bus=new BroadcastChannel("cross-thread");
assert.equal(locks,navigator.locks);
if(!isMainThread) {
  process.on("workerMessage",(value,source)=>{
    assert.equal(source,0);
    parentPort.postMessage(["direct",value]);
  });
  bus.onmessage=event=>{
    assert.equal(event.data,"ping");
    bus.postMessage("pong");
  };
  locks.request("gate", {mode:"shared"},async lock=>{
    assert.equal(lock.mode,"shared");
    const state=await locks.query();
    assert.ok(state.held.some(item=>item.name==="gate"));
    parentPort.postMessage(state.held[0].clientId);
    const [msg]=await once(parentPort,"message");
    assert.equal(msg,"release");
    bus.close();
  });
} else {
  async function run() {
    const http=process.getBuiltinModule("http");
    assert.equal(http.MessageEvent,MessageEvent);
    assert.equal(http.CloseEvent,CloseEvent);
    const end=new http.CloseEvent("close",{wasClean:true,code:65537,reason:123});
    assert.deepEqual([end.type,end.wasClean,end.code,end.reason],["close",true,1,"123"]);
    const receiver=new BroadcastChannel("cross-thread");
    const local={value:1};
    bus.postMessage(local);
    local.value=2;
    const {receiveMessageOnPort}=require("worker_threads");
    assert.deepEqual(receiveMessageOnPort(receiver),{message:{value:1}});
    assert.equal(receiveMessageOnPort(receiver),undefined);
    receiver.close();
    const worker=new Worker(__filename);
    const exit=once(worker,"exit");
    const [other]=await once(worker,"message");
    assert.equal(typeof other,"string");
    assert.deepEqual(await locks.query(),{held:[],pending:[]});
    await locks.request("gate",{mode:"shared"},async lock=>{
      assert.equal(lock.name,"gate");
      const state=await locks.query();
      assert.equal(state.held.length,1);
      assert.notEqual(state.held[0].clientId,other);
    });
    const pong=new Promise(resolve=>{bus.onmessage=e=>resolve(e.data);});
    bus.postMessage("ping");
    assert.equal(await pong,"pong");
    bus.close();
    const direct=once(worker,"message");
    await postMessageToThread(worker.threadId,{kind:"release",id:1});
    assert.deepEqual(await direct,[["direct",{kind:"release",id:1}]]);
    const controller=new AbortController();
    const pending=locks.request("gate",{signal:controller.signal},()=>assert.fail("aborted waiter granted"));
    const reason=new Error("cancel");
    controller.abort(reason);
    await assert.rejects(pending,error=>error===reason);
    assert.equal(await locks.request("gate",{ifAvailable:true},lock=>lock),null);
    const order=[];
    const exclusive=locks.request("gate",()=>{order.push("exclusive");});
    const shared=locks.request("gate",{mode:"shared"},()=>{order.push("shared");});
    assert.deepEqual((await locks.query()).pending.map(x=>x.mode),["exclusive","exclusive","shared"]);
    worker.postMessage("release");
    await Promise.all([exclusive,shared]);
    assert.deepEqual(order,["exclusive","shared"]);
    assert.deepEqual(await exit,[0]);
    assert.deepEqual(await locks.query(),{held:[],pending:[]});
    return {status:"PASS",order};
  }
  function finish(result) {
    const text=JSON.stringify(result);
    if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
    else console.log("result="+text);
  }
  run().then(finish,error=>{finish({status:"FAIL",error:String(error),stack:error.stack});process.exit(1);});
}
