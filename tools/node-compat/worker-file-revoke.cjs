// Spec: docs/specs/node-compat.md
"use strict";
const fs=require("fs");
const {Worker,workerData,parentPort,isMainThread}=require("worker_threads");
const workerFile=__filename;
if(!isMainThread) {
  const handle=workerData.handle;
  // The capability is for this transferred handle only, never a pathname.
  try {
    fs.createReadStream("worker-file.tmp");
    throw Error("worker gained ambient storage");
  } catch(e) {
    if(e.code!=="EACCES") throw e;
  }
  parentPort.once("message",()=>{
    const buf=Buffer.alloc(3);
    handle.read(buf,0,3,0).then(()=>{
      parentPort.postMessage({kind:"read-ok",data:buf.toString()});process.exitCode=2;
    },err=>{
      const code=err&&err.code;
      if(code!=="EACCES"&&code!=="EBADF"){parentPort.postMessage({kind:"read-err",code});process.exitCode=2;return;}
      if(buf.some(b=>b!==0)){parentPort.postMessage({kind:"read-mutated"});process.exitCode=2;return;}
      parentPort.postMessage({kind:"denied"});
    });
  });
  parentPort.postMessage({kind:"ready"});
} else {
  function state(v){cavettoEmit(JSON.stringify([["text",2,v]]));}
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","","pending"],["insert",1,2,null]]));
  async function run() {
    const path="worker-file.tmp";
    await fs.promises.writeFile(path,"hello world");
    const handle=await fs.promises.open(path,"r");
    const worker=new Worker(workerFile,{workerData:{handle},transferList:[handle]});
    let denied=false,failed=false;
    globalThis.__cavettoReceive=()=>{
      worker.postMessage("read");
      return JSON.stringify({accepted:true});
    };
    worker.on("message",m=>{
      if(m.kind==="ready") state("FILE_READY");
      else if(m.kind==="denied") denied=true;
      else {failed=true;state("FAIL "+JSON.stringify(m));}
    });
    worker.on("error",err=>{failed=true;state("FAIL "+err);});
    worker.on("exit",code=>{
      if(!failed) state(denied && code===0 ? "PASS" : "FAIL unexpected worker exit "+code);
    });
  }
  run().catch(err=>state("FAIL "+err));
}
