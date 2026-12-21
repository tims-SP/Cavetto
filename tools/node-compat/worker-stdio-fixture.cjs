// Spec: docs/specs/node-compat.md
// Run as an ordinary Node entry and as a packaged Cavetto app/worker pair.
"use strict";
const assert=require("assert").strict;
const {once}=require("events");
const {Worker,isMainThread,parentPort,workerData}=require("worker_threads");

if(!isMainThread) {
  if (workerData === "burst") {
    process.stdin.on("data", chunk => process.stdout.write(chunk));
    process.stdin.on("end", () => {
      for (let i = 0; i < 130; i++) process.stderr.write("x");
    });
    process.once("exit", () => {
      // No synchronous write may keep the worker alive for this microtask.
      Promise.resolve().then(() => {
        process.stderr.write("exit");
        process.stdout.write(Buffer.alloc(70000, 255));
        process.stdout.write("tail");
      });
    });
  } else if(workerData==="default") {
    // No options: stdin is an ended Readable, stdout/stderr default to the app streams.
    assert.ok(process.stdin instanceof require("stream").Readable);
    assert.equal(process.stdin.readable,true);
    process.stdout.write("default-out\n");
    process.stderr.write("default-err\n");
    parentPort.postMessage({default:true});
  } else {
    const chunks=[];
    process.stdin.on("data",chunk=>chunks.push(chunk));
    process.stdin.on("end",()=>{
      const all=Buffer.concat(chunks);
      process.stdout.write(Buffer.from([0,1,2,255,254,253]));
      process.stderr.write("err:"+all.toString("utf8"));
      parentPort.postMessage({len:all.length,head:all.subarray(0,8).toString("hex")});
    });
  }
} else {
  async function run() {
    const worker=new Worker(__filename,{stdin:true,stdout:true,stderr:true});
    const exit=once(worker,"exit");
    const out=[];
    const err=[];
    worker.stdout.on("data",c=>out.push(c));
    worker.stderr.on("data",c=>err.push(c));
    const payload=Buffer.from([0,1,2,3,250,251,252,253,254,255]);
    worker.stdin.write(payload.subarray(0,4));
    worker.stdin.write(payload.subarray(4));
    worker.stdin.end();
    const [msg]=await once(worker,"message");
    assert.equal(msg.len,payload.length);
    assert.equal(msg.head,payload.subarray(0,8).toString("hex"));
    assert.deepEqual(await exit,[0]);
    assert.deepEqual(Buffer.concat(out),Buffer.from([0,1,2,255,254,253]));
    assert.equal(Buffer.concat(err).toString("utf8"),"err:"+payload.toString("utf8"));

    // Default options: stdin is null, stdout/stderr still forward to the app.
    const defaults=new Worker(__filename,{workerData:"default"});
    const defaultExit=once(defaults,"exit");
    assert.equal(defaults.stdin,null);
    assert.ok(defaults.stdout);
    assert.ok(defaults.stderr);
    const dout=[];
    const derr=[];
    defaults.stdout.on("data",c=>dout.push(c));
    defaults.stderr.on("data",c=>derr.push(c));
    const [dmsg]=await once(defaults,"message");
    assert.equal(dmsg.default,true);
    assert.deepEqual(await defaultExit,[0]);
    assert.equal(Buffer.concat(dout).toString("utf8"),"default-out\n");
    assert.equal(Buffer.concat(derr).toString("utf8"),"default-err\n");

    // Backpressure: more than one 64 KiB chunk, drained before end.
    const big=new Worker(__filename,{stdin:true,stdout:true,stderr:true});
    const bigExit=once(big,"exit");
    const bigOut=[];
    const bigErr=[];
    big.stdout.on("data",c=>bigOut.push(c));
    big.stderr.on("data",c=>bigErr.push(c));
    const large=Buffer.alloc(80000,0x61);
    const accepted=big.stdin.write(large);
    assert.equal(accepted,false);
    if(!accepted) await once(big.stdin,"drain");
    big.stdin.end();
    const [bmsg]=await once(big,"message");
    assert.equal(bmsg.len,large.length);
    assert.equal(bmsg.head,large.subarray(0,8).toString("hex"));
    assert.deepEqual(await bigExit,[0]);
    assert.deepEqual(Buffer.concat(bigOut),Buffer.from([0,1,2,255,254,253]));
    assert.equal(Buffer.concat(bigErr).toString("utf8"),"err:"+large.toString("utf8"));
    // Exceed the old 1 MiB transport queue and the native inbox frame count.
    const burst = new Worker(__filename, {
      workerData: "burst", stdin: true, stdout: true, stderr: true,
    });
    const burstExit = once(burst, "exit");
    const output = [];
    const errors = [];
    burst.stdout.on("data", chunk => output.push(chunk));
    burst.stderr.on("data", chunk => errors.push(chunk));
    const input = Array.from({length: 18}, (_, i) => Buffer.alloc(65536, i));
    let completed = 0;
    for (const bytes of input) {
      burst.stdin.write(bytes, error => {
        assert.ifError(error);
        completed++;
      });
    }
    burst.stdin.end();
    assert.deepEqual(await burstExit, [0]);
    assert.equal(completed, input.length);
    const expected = Buffer.concat([...input, Buffer.alloc(70000, 255), Buffer.from("tail")]);
    const received = Buffer.concat(output);
    assert.equal(received.length, expected.length);
    assert.deepEqual(received, expected);
    assert.equal(Buffer.concat(errors).toString(), "x".repeat(130) + "exit");
    return {status: "PASS", len: msg.len, big: bmsg.len, completed};
  }
  function finish(result) {
    const text=JSON.stringify(result);
    if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
    else console.log("result="+text);
  }
  run().then(finish,error=>{finish({status:"FAIL",error:String(error),stack:error.stack});process.exit(1);});
}
