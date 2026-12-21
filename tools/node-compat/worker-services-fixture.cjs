// Spec: docs/specs/node-compat.md
// Run as an ordinary Node entry and as a packaged Cavetto app/worker pair.
"use strict";
const assert=require("assert").strict;
const {once}=require("events");
const {Worker,parentPort,isMainThread,BroadcastChannel,locks,postMessageToThread}=require("worker_threads");
// Marking must neither read .then nor construct a derived promise.
const {markPromiseAsHandled}=process.getBuiltinModule("util");
assert.equal(markPromiseAsHandled,process.getBuiltinModule("sys").markPromiseAsHandled);
const {getCallSites}=process.getBuiltinModule("util");
assert.equal(getCallSites,process.getBuiltinModule("sys").getCallSites);
const [frame]=getCallSites(1);
assert.equal(Object.getPrototypeOf(frame),null);
assert.equal(typeof frame.scriptId,"string");
assert.ok(frame.lineNumber>=1&&frame.columnNumber>=1&&frame.columnNumber===frame.column);
assert.equal(typeof globalThis.__cavettoCallSites,"undefined");
const settled=Promise.reject("handled");
Object.defineProperty(settled,"then",{get(){throw Error("observed then")}});
Object.defineProperty(settled,"constructor",{get(){throw Error("observed species")}});
assert.equal(markPromiseAsHandled(settled),undefined);
assert.equal(markPromiseAsHandled(settled),undefined);
const pending=Promise.withResolvers();
markPromiseAsHandled(pending.promise);
pending.reject("handled");
assert.throws(()=>markPromiseAsHandled({then(){}}),{code:"ERR_INVALID_ARG_TYPE"});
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
    for(const [ctor,fields] of [[MessageEvent,["data","origin","lastEventId","source","ports"]],[CloseEvent,["reason","wasClean","code"]]]) {
      for(const field of fields) {
        const desc=Object.getOwnPropertyDescriptor(ctor.prototype,field);
        assert.equal(typeof desc.get,"function");
        assert.equal(desc.set,undefined);
        assert.equal(desc.enumerable,true);
      }
    }
    const {port1,port2}=new MessageChannel();
    assert.equal(port1.onmessageerror,null);
    const received=new Promise(resolve=>{port1.onmessage=event=>{
      assert.ok(event instanceof MessageEvent);
      assert.equal(event.target,port1);
      assert.equal(event.currentTarget,port1);
      resolve(event.data);
    };});
    port2.postMessage("local");
    assert.equal(await received,"local");
    port1.close();
    port2.close();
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
