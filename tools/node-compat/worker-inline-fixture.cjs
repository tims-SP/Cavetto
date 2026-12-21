// Spec: docs/specs/node-compat.md
"use strict";
const {Worker}=require("node:worker_threads");
const assert=require("node:assert/strict");
function result(worker){
  return new Promise((resolve,reject)=>{
    const messages=[];
    worker.on("error",reject);
    worker.on("message",v=>messages.push(v));
    worker.on("exit",code=>resolve({code,messages}));
  });
}
const success=new Worker(`
  const {parentPort}=require("worker_threads");
  const {checkPrime,setFips,getFips}=require("crypto");
  for(const value of [0,1]){
    try {setFips(value);throw Error("worker changed provider");}
    catch(error){
      if(!(error instanceof TypeError)||error.code!=="ERR_WORKER_UNSUPPORTED_OPERATION")
        throw error;
    }
  }
  if(getFips()!==0)throw Error("unexpected FIPS mode");
  const value=Buffer.of(23);
  checkPrime(value,(error,yes)=>{
    if(error)throw error;
    parentPort.postMessage(yes);
  });
  value[0]=24;
`,{eval:true});
const early=new Worker(`
  const {parentPort}=require("worker_threads");
  process.on("exit",code=>parentPort.postMessage(code));
  require("crypto").generatePrime(256,()=>parentPort.postMessage("late"));
  process.exit(17);
  parentPort.postMessage("unreachable");
`,{eval:true});
Promise.all([result(success),result(early)]).then(rows=>{
  assert.deepEqual(rows,[{code:0,messages:[true]},{code:17,messages:[17]}]);
  const line=JSON.stringify({status:"PASS",rows});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
  else console.log("result="+line);
});
