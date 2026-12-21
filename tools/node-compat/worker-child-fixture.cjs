// Spec: docs/specs/node-compat.md
"use strict";
const assert=require("assert").strict;
const {Worker,isMainThread,parentPort}=require("worker_threads");
const {spawnSync,execFileSync}=require("child_process");
const {once}=require("events");

function finish(result) {
  const text=JSON.stringify(result);
  if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
  else console.log("result="+text);
}
if(process.argv[2]==="child") {
  const reply=JSON.stringify([process.env.APP_PARENT,process.env.APP_WORKER,process.env.EXTRA,process.env.DELETED]);
  process.getBuiltinModule("fs").writeSync(1,Buffer.from(reply));
  if(typeof cavettoEmit==="function") finish({status:"PASS"});
} else if(!isMainThread) {
  const args=[__filename,"child"];
  process.env.APP_WORKER="雪";
  delete process.env.DELETED;
  const normal=spawnSync(process.execPath,args);
  assert.ifError(normal.error);
  assert.equal(normal.status,0);
  assert.equal(normal.signal,null);
  assert.ok(normal.pid>0);
  assert.ok(Buffer.isBuffer(normal.stdout));
  assert.equal(normal.stderr.length,0);
  assert.deepEqual(JSON.parse(normal.stdout.toString()),["inherited","雪",null,null]);
  const custom=execFileSync(process.execPath,args,{env:{EXTRA:42},encoding:"utf8"});
  assert.equal(typeof custom,"string");
  assert.deepEqual(JSON.parse(custom),[null,null,"42",null]);
  const small=spawnSync(process.execPath,args,{maxBuffer:1});
  assert.equal(small.error?.code,"ENOBUFS");
  if(process.execPath==="/cavetto") {
    const denied=spawnSync(process.execPath,[__filename,"unlisted"]);
    assert.equal(denied.error?.code,"EACCES");
    assert.equal(denied.pid,0);
    assert.equal(denied.stdout,undefined);
  }
  parentPort.postMessage({status:"PASS",inherited:true,replaced:true,overflow:true});
} else {
  async function run() {
    process.env.APP_PARENT="inherited";
    process.env.DELETED="parent";
    const worker=new Worker(__filename);
    const exit=once(worker,"exit");
    const [reply]=await once(worker,"message");
    assert.deepEqual(await exit,[0]);
    assert.equal(process.env.DELETED,"parent");
    assert.equal(process.env.APP_WORKER,undefined);
    return reply;
  }
  run().then(finish,error=>{finish({status:"FAIL",error:String(error),stack:error.stack});process.exit(1);});
}
