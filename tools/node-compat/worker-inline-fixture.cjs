// Spec: docs/specs/node-compat.md
"use strict";
const {Worker, SHARE_ENV} = require("node:worker_threads");
process.env.CAVETTO_EXIT_TEST = "initial";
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
  process.on("exit", code => {
    parentPort.postMessage(code);
    Promise.resolve().then(() => parentPort.postMessage("drained"));
  });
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
  Promise.resolve().then(() => parentPort.postMessage("queued"));
  try {
    process.exit(17);
  } catch {
    parentPort.postMessage("caught");
  }
  parentPort.postMessage("unreachable");
`,{eval:true});
const duringJob = new Worker(`
  const {parentPort} = require("worker_threads");
  process.on("exit", code => parentPort.postMessage(code));
  Promise.resolve().then(() => process.exit(23));
  Promise.resolve().then(() => {
    process.env.CAVETTO_EXIT_TEST = "changed";
    parentPort.postMessage("queued after exit");
  });
`, {eval: true, env: SHARE_ENV});
const nested = new Worker(`
  const {parentPort} = require("worker_threads");
  process.on("exit", code => {
    parentPort.postMessage(code);
    process.exit(19);
    parentPort.postMessage("unreachable");
  });
`, {eval: true});
function finish(outcome) {
  const line = JSON.stringify(outcome);
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
  else console.log("result="+line);
}
Promise.all([result(success), result(early), result(duringJob), result(nested)]).then(
  rows => finish({status: "PASS", rows, shared: process.env.CAVETTO_EXIT_TEST}),
  error => finish({status: "FAIL", message: String(error)}),
);
