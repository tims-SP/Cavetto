// Spec: docs/specs/node-compat.md
// Compare TLS-wrap interop from real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-wrap-"));
const probe=join(dir,"wrap.cjs");
// Single default identity anchored in an explicit test CA.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultKey=read(defaultKeyPath);
const defaultCA=read(join(keys,"ca1-cert.pem"));
const script=String.raw`{
  const tls=process.getBuiltinModule("tls");
  const net=process.getBuiltinModule("net");
  const native=typeof cavettoEmit==="function";
  const cert=${JSON.stringify(defaultCert)};
  const key=${JSON.stringify(defaultKey)};
  const ca=${JSON.stringify(defaultCA)};
  const result={};
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  let secureCount=0,syncSecure=false,inConstructor=false;
  const server=net.createServer(raw=>{
    const identity=CONTEXT?{secureContext:tls.createSecureContext({key,cert})}:{key,cert};
    if(native){
      let code;
      try { new tls.TLSSocket(raw,{isServer:true,key,cert:cert+"\n"}); }
      catch(e) { code=e.code; }
      if(code!=="EACCES" || raw.destroyed)throw Error("identity check did not preserve raw socket");
    }
    inConstructor=true;
    const s=new tls.TLSSocket(raw,{server,isServer:true,...identity,ALPNProtocols:["http/1.1"]});
    s.on("error",fail("server-tls"));
    s.on("secure",()=>{
      secureCount++;
      syncSecure ||= inConstructor;
      result.serverProtocol=s.getProtocol();
      result.serverAlpn=s.alpnProtocol;
      s.end("done");
    });
    inConstructor=false;
  });
  server.on("error",fail("server"));
  server.listen(0,"127.0.0.1",()=>{
    const client=tls.connect({ca,servername:"localhost",host:"127.0.0.1",port:server.address().port,
      ALPNProtocols:["h2","http/1.1"]});
    let data="";
    let connected=false;
    client.on("error",fail("client"));
    client.on("secureConnect",()=>{
      connected=true;
      result.clientAlpn=client.alpnProtocol;
      result.protocol=client.getProtocol();
    });
    client.on("data",chunk=>{data+=chunk});
    client.on("end",()=>client.end());
    client.on("close",()=>{
      result.connected=connected;
      result.body=data;
      result.serverSecureOnce=secureCount===1;
      result.noSyncSecure=!syncSecure;
      server.close(()=>{
        result.serverClosed=true;
        result.clientAlpn=result.clientAlpn??null;
        result.serverAlpn=result.serverAlpn??null;
        finish();
      });
    });
  });
}`;
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:20000,
    env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:defaultCA,
      BENCH_SERVER_CERT:defaultCert,BENCH_SERVER_KEY:defaultKey}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  const err=r.stderr??"";
  if(err.includes(defaultKey)||err.includes("BEGIN PRIVATE KEY")||err.includes("BEGIN RSA PRIVATE KEY"))
    assert.fail("raw secret in stderr");
  assert.ok(r.status===0 && line,"wrap subprocess failed: "+r.status);
  return JSON.parse(JSON.parse(line).payload) as {
    connected:boolean;body:string;clientAlpn:string|null;serverAlpn:string|null;protocol:string;
    serverProtocol:string;serverSecureOnce:boolean;noSyncSecure:boolean;serverClosed:boolean;
  };
}
try {
  for(const context of [false,true]) {
    writeFileSync(probe,script.replace("CONTEXT",String(context)));
    const ref=run(process.execPath,[probe]);
    assert.equal(ref.serverProtocol,"TLSv1.3");
    assert.equal(ref.connected,true);
    assert.equal(ref.body,"done");
    assert.equal(ref.protocol,"TLSv1.3");
    assert.equal(ref.clientAlpn,"http/1.1");
    assert.equal(ref.serverAlpn,"http/1.1");
    assert.equal(ref.serverSecureOnce,true);
    assert.equal(ref.noSyncSecure,true);
    assert.equal(ref.serverClosed,true);
    const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
    assert.deepEqual(actual,ref);
  }
  console.log(JSON.stringify({status:"PASS",cases:2}));
} finally {rmSync(dir,{recursive:true,force:true})}
