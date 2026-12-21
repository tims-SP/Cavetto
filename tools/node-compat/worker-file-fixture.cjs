// Spec: docs/specs/node-compat.md
"use strict";
const assert=require("assert").strict;
const fs=require("fs");
const {Worker,workerData,parentPort,isMainThread}=require("worker_threads");
const size=100003;
if(!isMainThread) {
  const {handle,alias}=workerData;
  assert.strictEqual(handle,alias);
  assert.ok(handle.fd>=0);
  handle.read(Buffer.alloc(5),0,5,20).then(({buffer,bytesRead})=>{
    assert.strictEqual(bytesRead,5);
    assert.strictEqual(buffer.toString(),"AAAAA");
    const stream=fs.createReadStream(null,{fd:handle});
    let total=0;
    stream.on("data",chunk=>{
      assert.ok(chunk.every(b=>b===65));
      total+=chunk.length;
    });
    stream.once("close",()=>{
      assert.strictEqual(handle.fd,-1);
      parentPort.postMessage({size:total,closed:true});
    });
  });
} else {
  function finish(result) {
    const text=JSON.stringify(result);
    if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
    else console.log("result="+text);
  }
  async function run() {
    const path="worker-file.tmp";
    await fs.promises.writeFile(path,Buffer.alloc(size,65));
    const handle=await fs.promises.open(path,"r");
    let closedEmitted=false;
    handle.on("close",()=>{closedEmitted=true;});
    assert.throws(()=>new Worker(__filename,{workerData:{handle}}),
      {name:"DataCloneError",code:25});
    assert.throws(()=>new Worker(__filename,{workerData:handle,transferList:[handle,handle]}),
      {name:"DataCloneError",code:25});
    assert.ok(handle.fd>=0);
    const worker=new Worker(__filename,{workerData:{handle,alias:handle},transferList:[handle]});
    const {once}=require("events");
    const completion=Promise.all([once(worker,"message"),once(worker,"exit")]);
    try {
      assert.strictEqual(handle.fd,-1);
      await assert.rejects(handle.read(Buffer.alloc(5),0,5,0),{code:"EBADF"});
      const [[packet],[code]]=await completion;
      assert.strictEqual(code,0);
      assert.strictEqual(packet.size,size);
      assert.strictEqual(packet.closed,true);
      assert.strictEqual(closedEmitted,false);
      return {status:"PASS",size,closed:packet.closed};
    } finally {
      await fs.promises.unlink(path);
    }
  }
  run().then(finish,error=>finish({status:"FAIL",error:String(error),stack:error.stack}));
}
