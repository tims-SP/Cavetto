// Spec: docs/specs/node-compat.md
"use strict";
const assert=require("assert").strict;
const fs=require("fs");
const {Worker,workerData,parentPort,isMainThread}=require("worker_threads");
const path="worker-file-return.tmp";
const size=60001;
const content="A".repeat(size);
if(!isMainThread){
  parentPort.once("message",async ({handle})=>{
    assert.strictEqual(await workerData.readFile("utf8"),content);
    await workerData.close();
    const {buffer}=await handle.read(Buffer.alloc(3),0,3,null);
    assert.strictEqual(buffer.toString(),"AAA");
    parentPort.postMessage({handle,alias:handle},[handle]);
    assert.strictEqual(handle.fd,-1);
  });
} else {
  function finish(result) {
    const text=JSON.stringify(result);
    if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
    else console.log("result="+text);
  }
  async function run() {
    const {once}=require("events");
    await fs.promises.writeFile(path,content);
    try {
      const copy=await fs.promises.open(path,"r");
      const handle=await fs.promises.open(path,"r");
      const worker=new Worker(__filename,{workerData:copy,transferList:[copy]});
      const completion=Promise.all([once(worker,"message"),once(worker,"exit")]);
      worker.postMessage({handle},[handle]);
      assert.strictEqual(handle.fd,-1);
      const [[returned],[code]]=await completion;
      assert.strictEqual(code,0);
      assert.strictEqual(returned.handle,returned.alias);
      assert.ok(returned.handle.fd>=0);
      const rest=await returned.handle.readFile("utf8");
      assert.strictEqual(rest,content.slice(3));
      await returned.handle.close();
      return {status:"PASS",size:rest.length,closed:returned.handle.fd===-1};
    } finally { await fs.promises.unlink(path); }
  }
  run().then(finish,error=>finish({status:"FAIL",error:String(error),stack:error.stack}));
}
