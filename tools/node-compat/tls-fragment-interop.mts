// Spec: docs/specs/node-compat.md
// Compare TLSSocket#setMaxSendFragment on real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-fragment-"));
const probe=join(dir,"fragment.cjs");
// Same chain fixtures as tls-control-interop: the leaf is signed by an
// intermediate and the root is the trust anchor. The key is read from disk by
// the reference process only.
const chainCert=read(join(keys,"leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"intermediate-ca.pem"));
const chainKeyPath=join(keys,"leaf-from-intermediate-key.pem");
const chainCA=read(join(keys,"fake-startcom-root-cert.pem"));
writeFileSync(probe,String.raw`{
  const tls=process.getBuiltinModule("tls");
  const fs=process.getBuiltinModule("fs");
  const native=typeof cavettoEmit==="function";
  const options=native?{}:{cert:${JSON.stringify(chainCert)},key:fs.readFileSync(${JSON.stringify(chainKeyPath)})};
  const result={};
  const record=(name,fn)=>{
    try{result[name]=fn()??null}
    catch(e){result[name]=[e.name,e.code??null]}
  };
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const maxChunk=768;
  const payload=Buffer.alloc(10000);
  for(let i=0;i<payload.length;i++)payload[i]=i%251;
  // Second live case: the client destroys itself inside its 'end' listener,
  // exactly like the official test-tls-max-send-fragment.js. The server must
  // still observe a clean TLS shutdown with close_notify.
  const runImmediateDestroy=done=>{
    const server2=tls.createServer(options,c=>{
      c.on("error",fail("server2"));
      if(!c.setMaxSendFragment(maxChunk))throw new Error("fragment limit rejected");
      c.end(payload);
    });
    server2.on("error",fail("server2"));
    server2.listen(0,"127.0.0.1",()=>{
      const port=server2.address().port;
      let received2=0,maxRead2=0;
      const parts2=[];
      const c=tls.connect({host:"127.0.0.1",port,ca:${JSON.stringify(chainCA)},servername:"localhost"},()=>{
        c.on("data",chunk=>{
          maxRead2=Math.max(maxRead2,chunk.length);
          received2+=chunk.length;
          parts2.push(chunk);
        });
        c.on("end",()=>{
          const got=Buffer.concat(parts2);
          result.immediateReceived=received2;
          result.immediateMaxRead=maxRead2;
          result.immediatePayloadMatches=got.length===payload.length&&got.equals(payload);
          c.destroy();
          server2.close(done);
        });
      });
      c.on("error",fail("client2"));
    });
  };
  const server=tls.createServer(options,c=>{
    c.on("error",fail("server"));
    // Argument validation on a live server socket.
    record("noArg",()=>c.setMaxSendFragment());
    for(const [name,value] of [["null",null],["undefined",undefined],["empty",""],["object",{}],["false",false],["true",true],["array",[]]]){
      record("bad_"+name,()=>c.setMaxSendFragment(value));
    }
    for(const [name,value] of [["nan",NaN],["infinity",Infinity],["tooBig",2**31],["tooSmall",-2147483649],["fraction",1.5]]){
      record("range_"+name,()=>c.setMaxSendFragment(value));
    }
    record("symbol",()=>c.setMaxSendFragment(Symbol()));
    // Negative int32 values are valid arguments but unsupported sizes.
    record("negative",()=>c.setMaxSendFragment(-1));
    // Out-of-range sizes are rejected without changing the previous bound.
    record("below",()=>c.setMaxSendFragment(511));
    record("above",()=>c.setMaxSendFragment(16385));
    record("boundaryLow",()=>c.setMaxSendFragment(512));
    record("boundaryHigh",()=>c.setMaxSendFragment(16384));
    // A larger accepted size still preserves the earlier 512-byte split.
    record("set",()=>c.setMaxSendFragment(maxChunk));
    c.write(payload,()=>{
      result.serverWriteDone=(result.serverWriteDone??0)+1;
      // A rejected size after sending must keep the previous bound.
      record("rejectedKeepsBound",()=>c.setMaxSendFragment(511));
      c.end();
    });
  });
  server.on("error",fail("server"));
  server.listen(0,"127.0.0.1",()=>{
    const port=server.address().port;
    let received=0,maxRead=0,chunks=0;
    const parts=[];
    const c=tls.connect({host:"127.0.0.1",port,ca:${JSON.stringify(chainCA)},servername:"localhost"},()=>{
      c.on("data",chunk=>{
        chunks++;
        maxRead=Math.max(maxRead,chunk.length);
        received+=chunk.length;
        parts.push(chunk);
      });
      c.on("end",()=>{
        const got=Buffer.concat(parts);
        result.received=received;
        result.maxRead=maxRead;
        result.fragmented=chunks>1;
        result.payloadMatches=got.length===payload.length&&got.equals(payload);
        c.end();
        server.close(()=>runImmediateDestroy(finish));
      });
    });
    c.on("error",fail("client"));
  });
}`);
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:12000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:chainCA,
      BENCH_SERVER_CERT:chainCert,BENCH_SERVER_KEY:read(chainKeyPath)}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(-650));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  const ref=run(process.execPath,[probe]);
  const actual=run(resolve(exe!),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(ref.received,10000,"reference payload was not fully received");
  assert.equal(ref.payloadMatches,true,"reference payload bytes did not match");
  assert.equal(ref.serverWriteDone,1,"reference server write callback did not fire exactly once");
  assert.equal(actual.received,10000,"native payload was not fully received");
  assert.equal(actual.payloadMatches,true,"native payload bytes did not match");
  assert.equal(actual.serverWriteDone,1,"native server write callback did not fire exactly once");
  // Both implementations keep the smallest accepted bound, so the observed
  // read size must match exactly and stay within the requested limit.
  assert.ok(ref.maxRead<=768,"reference read exceeded the fragment bound");
  assert.ok(actual.maxRead<=768,"native read exceeded the fragment bound");
  assert.equal(ref.immediateReceived,10000,"reference immediate-destroy payload was not fully received");
  assert.equal(ref.immediatePayloadMatches,true,"reference immediate-destroy payload bytes did not match");
  assert.equal(actual.immediateReceived,10000,"native immediate-destroy payload was not fully received");
  assert.equal(actual.immediatePayloadMatches,true,"native immediate-destroy payload bytes did not match");
  assert.ok(ref.immediateMaxRead<=768,"reference immediate-destroy read exceeded the fragment bound");
  assert.ok(actual.immediateMaxRead<=768,"native immediate-destroy read exceeded the fragment bound");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
} finally {rmSync(dir,{recursive:true,force:true})}
