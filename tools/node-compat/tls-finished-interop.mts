// Spec: docs/specs/node-compat.md
// Compare TLSSocket.getFinished()/getPeerFinished() from real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-finished-"));
const probe=join(dir,"finished.cjs");
const cert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const key=read(join(keys,"non-trusted-leaf-from-intermediate-key.pem"));
const ca=read(join(keys,"ca1-cert.pem"));

const script=(proto:string)=>String.raw`{
  const tls=process.getBuiltinModule("tls");
  const native=typeof cavettoEmit==="function";
  const cert=${JSON.stringify(cert)};
  const key=${JSON.stringify(key)};
  const ca=${JSON.stringify(ca)};
  const PROTO=${JSON.stringify(proto)};
  const result={protocol:PROTO};
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const snapshot=(sock,where)=>{
    const own=sock.getFinished();
    const peer=sock.getPeerFinished();
    if(!Buffer.isBuffer(own)||!Buffer.isBuffer(peer))throw Error(where+" missing Finished");
    if(own.length!==peer.length || !(PROTO==="TLSv1.2"?[12]:[32,48]).includes(own.length))
      throw Error(where+" verify_data length");
    const copy=sock.getFinished(),peerCopy=sock.getPeerFinished();
    copy[0]^=255;
    peerCopy[0]^=255;
    if(!own.equals(sock.getFinished())||!peer.equals(sock.getPeerFinished()))
      throw Error(where+" copy aliases state");
    return {own,peer};
  };
  let server,client,serverValues,clientValues;
  let closed=0;
  const complete=s=>{
    if(s.getFinished()!==null||s.getPeerFinished()!==null)throw Error("post-close state");
    if(++closed!==2)return;
    result.localOwnMatchesPeerPeer=clientValues.own.equals(serverValues.peer);
    result.localPeerMatchesPeerOwn=clientValues.peer.equals(serverValues.own);
    result.distinct=!clientValues.own.equals(clientValues.peer);
    server.close(finish);
  };
  const options={key,cert,minVersion:PROTO,maxVersion:PROTO};
  server=tls.createServer(options);
  server.on("secureConnection",sock=>{
    sock.resume();
    sock.on("error",fail("server-tls"));
    sock.on("end",()=>sock.end());
    serverValues=snapshot(sock,"server");
    if(sock.getProtocol()!==PROTO)throw Error("server protocol");
    sock.on("close",()=>complete(sock));
    sock.write("ready");
  });
  server.on("tlsClientError",fail("server-tlsClientError"));
  server.on("error",fail("server"));
  server.listen(0,"127.0.0.1",()=>{
    client=tls.connect({ca,servername:"localhost",host:"127.0.0.1",port:server.address().port,
      minVersion:PROTO,maxVersion:PROTO});
    client.on("error",fail("client"));
    client.once("data",()=>client.end());
    client.on("secureConnect",()=>{
      clientValues=snapshot(client,"client");
      if(client.getProtocol()!==PROTO)throw Error("client protocol");
    });
    client.on("close",()=>complete(client));
  });
  // Empty socket before and after destroy.
  const empty=new tls.TLSSocket();
  const emptyBeforeOwn=empty.getFinished();
  const emptyBeforePeer=empty.getPeerFinished();
  empty.destroy();
  const emptyAfterOwn=empty.getFinished();
  const emptyAfterPeer=empty.getPeerFinished();
  if(emptyAfterOwn!==null||emptyAfterPeer!==null)throw Error("empty after destroy not null");
  result.emptyDestroyed=empty.destroyed;
  result.emptyBefore=[emptyBeforeOwn===undefined,emptyBeforePeer===undefined];
  result.emptyAfter=[emptyAfterOwn===null,emptyAfterPeer===null];
}`;

function run(command:string,args:string[],proto:string) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:30000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:ca,
      BENCH_SERVER_CERT:cert,BENCH_SERVER_KEY:key,FINISHED_PROTOCOL:proto}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  const err=r.stderr??"";
  if(err.includes(key)||err.includes("BEGIN PRIVATE KEY")||err.includes("BEGIN RSA PRIVATE KEY"))
    assert.fail("raw secret in stderr");
  assert.ok(r.status===0 && line,"finished subprocess failed: "+r.status+" "+err);
  return JSON.parse(JSON.parse(line).payload) as {
    protocol:string;localOwnMatchesPeerPeer:boolean;localPeerMatchesPeerOwn:boolean;
    distinct:boolean;
    emptyDestroyed:boolean;emptyBefore:boolean[];emptyAfter:boolean[];
  };
}

try {
  for(const proto of ["TLSv1.2","TLSv1.3"]) {
    writeFileSync(probe,script(proto));
    const ref=run(process.execPath,[probe],proto);
    assert.equal(ref.protocol,proto);
    assert.equal(ref.localOwnMatchesPeerPeer,true);
    assert.equal(ref.localPeerMatchesPeerOwn,true);
    assert.equal(ref.distinct,true);
    assert.equal(ref.emptyDestroyed,true);
    assert.deepEqual(ref.emptyBefore,[true,true]);
    assert.deepEqual(ref.emptyAfter,[true,true]);
    const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],proto);
    assert.deepEqual(actual,ref);
  }
  console.log(JSON.stringify({status:"PASS",cases:2}));
} finally {rmSync(dir,{recursive:true,force:true})}
