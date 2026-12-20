// Spec: docs/specs/node-compat.md
// Compare TLS connection lifecycle controls on real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-control-"));
const probe=join(dir,"control.cjs");
// Chain fixtures: the leaf is signed by an intermediate, and the root is the
// trust anchor. The key is read from disk by the reference process only.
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
  // Any unexpected socket error must fail the probe instead of being hidden.
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  function rejectReuse(socket) {
    if (!native) return;
    try {
      socket.connect({host: "127.0.0.1", port: server.address().port});
    } catch (error) {
      if (error.code === "ENOTSUP") return;
      throw error;
    }
    throw Error("TLS socket reuse accepted");
  }
  // 1. Pre-dial validation on an unconnected TLSSocket. Node aborts the
  // process if setServername is called on a connected or destroyed socket,
  // so those cases are recorded externally and never invoked here.
  const pre=new tls.TLSSocket();
  record("setServernameBadType",()=>pre.setServername(1));
  record("setServernameEmpty",()=>pre.setServername(""));
  record("setServernameOk",()=>pre.setServername("localhost"));
  result.preServername=pre.servername;
  // 2. One real handshake with a payload, then the lifecycle controls.
  const server=tls.createServer(options,s=>{
    s.on("error",fail("server"));
    rejectReuse(s);
    record("serverSetServername",()=>s.setServername("other"));
    s.end("ok");
  });
  server.on("error",fail("server"));
  server.listen(0,"127.0.0.1",()=>{
    const port=server.address().port;
    let secure=false,payload="",renegSync=null,renegCode=null,renegCalled=false;
    const s=tls.connect({host:"127.0.0.1",port,ca:${JSON.stringify(chainCA)},servername:"localhost"},()=>{
      secure=true;
      rejectReuse(s);
      record("disableRenegotiation",()=>s.disableRenegotiation());
      record("renegotiateAfterDisable",()=>{
        let called=false;
        const r=s.renegotiate(()=>{called=true});
        return [r,called];
      });
      record("renegotiateBadCallback",()=>s.renegotiate({},1));
      record("renegotiateBadOptions",()=>s.renegotiate("x"));
      // Successful initiation: returns false and reports an Error asynchronously.
      let synchronous=true;
      renegSync=s.renegotiate({},e=>{
        result.callbackSynchronous=synchronous;
        renegCalled=true;
        renegCode=e instanceof Error?e.code:null;
      });
      synchronous=false;
      s.resume();
    });
    s.on("data",chunk=>{payload+=chunk.toString("utf8")});
    s.on("error",fail("client"));
    s.once("close",()=>{
      result.handshake=secure;
      result.payload=payload;
      result.renegotiateSync=renegSync;
      result.renegotiateCalled=renegCalled;
      result.renegotiateCode=renegCode;
      // 3. Native-only second secure dial: an unconnected TLSSocket with a
      // preconfigured SNI, confirmed against the same server.
      if(!native){server.close(finish);return}
      const second=new tls.TLSSocket();
      second.setServername("localhost");
      let secondSecure=false,secondPayload="";
      second.on("secureConnect",()=>{secondSecure=true;second.resume()});
      second.on("data",chunk=>{secondPayload+=chunk.toString("utf8")});
      second.on("error",fail("second"));
      second.once("close",()=>{
        rejectReuse(second);
        result.secondDial=[secondSecure,secondPayload];
        server.close(finish);
      });
      second.connect({host:"127.0.0.1",port,ca:${JSON.stringify(chainCA)}});
      rejectReuse(second);
    });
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
  assert.equal(ref.handshake,true,"reference handshake did not complete");
  assert.equal(ref.payload,"ok","reference payload mismatch");
  assert.equal(ref.preServername,null);
  assert.deepEqual(ref.setServernameBadType,["TypeError","ERR_INVALID_ARG_TYPE"]);
  assert.equal(ref.setServernameEmpty,null);
  assert.deepEqual(ref.serverSetServername,["Error","ERR_TLS_SNI_FROM_SERVER"]);
  assert.equal(ref.renegotiateSync,false,"renegotiate must return false");
  assert.equal(ref.callbackSynchronous,false);
  assert.equal(ref.renegotiateCalled,true,"renegotiate callback did not run");
  assert.equal(typeof ref.renegotiateCode,"string","renegotiate callback must receive an Error");
  assert.deepEqual(ref.renegotiateBadCallback,["TypeError","ERR_INVALID_ARG_TYPE"]);
  assert.deepEqual(ref.renegotiateBadOptions,["TypeError","ERR_INVALID_ARG_TYPE"]);
  const {secondDial,...shared}=actual;
  assert.deepEqual(shared,ref);
  assert.deepEqual(secondDial,[true,"ok"],"native preconfigured SNI dial failed");
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
} finally {rmSync(dir,{recursive:true,force:true})}
