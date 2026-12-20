// Spec: docs/specs/node-compat.md. Exercise the same handoff on stock Node
// and in two isolated SpiderMonkey realms, with more than one transport frame.
"use strict";
const assert=require("assert").strict;
const net=require("net");
const {once}=require("events");
const {Worker,workerData,parentPort,isMainThread,markAsUntransferable}=require("worker_threads");
const bytes=131173;
if(!isMainThread) {
  const {back}=workerData;
  assert.ok(back instanceof net.BoundSocket);
  assert.throws(()=>parentPort.postMessage(back,[back,back]),{name:"DataCloneError"});
  parentPort.postMessage({back,port:back.address().port},[back]);
  assert.throws(()=>back.address(),{code:"ERR_SOCKET_HANDLE_ADOPTED"});
  parentPort.once("message",({bound,aliases,spare})=>{
    assert.ok(bound instanceof net.BoundSocket);
    assert.strictEqual(bound,aliases[0]);
    assert.ok(bound.fd()>=0);
    assert.notEqual(bound.address().port,spare.address().port);
    spare.close();
    assert.throws(()=>spare.address(),{code:"ERR_SOCKET_HANDLE_ADOPTED"});
    const server=net.createServer({allowHalfOpen:true},socket=>{
      assert.ok(socket instanceof net.Socket);
      assert.strictEqual(socket.localPort,server.address().port);
      const chunks=[];
      socket.on("data",part=>chunks.push(part));
      socket.once("end",()=>{
        const request=Buffer.concat(chunks);
        assert.deepEqual(request,Buffer.alloc(bytes,0xa9));
        socket.end(request);
      });
      socket.once("close",()=>server.close(()=>parentPort.close()));
    });
    server.listen(bound,()=>{
      assert.throws(()=>bound.fd(),{code:"ERR_SOCKET_HANDLE_ADOPTED"});
      parentPort.postMessage(server.address().port);
    });
  });
} else {
  function finish(result) {
    const text=JSON.stringify(result);
    if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
    else console.log("result="+text);
  }
  async function run() {
    const host="127.0.0.1";
    const startup=new net.BoundSocket({host});
    const orphan=new net.BoundSocket({host});
    const original=startup.address().port;
    const released=orphan.address().port;
    const worker=new Worker(__filename,{workerData:{back:startup,orphan},transferList:[startup,orphan]});
    try {
      for(const h of [startup,orphan]) assert.throws(()=>h.fd(),{code:"ERR_SOCKET_HANDLE_ADOPTED"});
      const [packet]=await once(worker,"message");
      assert.ok(packet.back instanceof net.BoundSocket);
      assert.equal(packet.port,original);
      assert.equal(packet.back.address().port,original);
      packet.back.close();
      const bound=new net.BoundSocket({host});
      const spare=new net.BoundSocket({host});
      const {port}=bound.address();
      for(const list of [[],[bound,bound],[bound,{}]]) {
        assert.throws(()=>worker.postMessage({bound},list),{name:"DataCloneError"});
        assert.equal(bound.address().port,port);
      }
      const blocked=new net.BoundSocket({host});
      markAsUntransferable(blocked);
      assert.throws(()=>worker.postMessage(blocked,[blocked]),{name:"DataCloneError"});
      blocked.close();
      const exited=once(worker,"exit");
      const listening=once(worker,"message");
      worker.postMessage({bound,aliases:[bound],spare},[spare,bound]);
      for(const socket of [bound,spare]) assert.throws(()=>socket.close(),{code:"ERR_SOCKET_HANDLE_ADOPTED"});
      assert.deepEqual(await listening,[port]);
      const client=net.connect({host,port});
      const received=[];
      client.on("data",chunk=>received.push(chunk));
      const end=once(client,"end");
      const request=Buffer.alloc(bytes,0xa9);
      client.end(request);
      await end;
      assert.deepEqual(Buffer.concat(received),request);
      assert.deepEqual(await exited,[0]);
      const reclaimed=new net.BoundSocket({host,port:released});
      assert.equal(reclaimed.address().port,released);
      reclaimed.close();
      return {status:"PASS",bytes,handles:4};
    } finally {await worker.terminate();}
  }
  run().then(finish,error=>{finish({status:"FAIL",error:String(error),stack:error.stack});process.exit(1);});
}
