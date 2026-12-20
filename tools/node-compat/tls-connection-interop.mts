// Spec: docs/specs/node-compat.md
// Compare TLS tls.Server connection-event interop from real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-conn-"));
const probe=join(dir,"conn.cjs");
// Single default identity anchored in an explicit test CA.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultKey=read(defaultKeyPath);
const defaultCA=read(join(keys,"ca1-cert.pem"));
const script=String.raw`{
  const net=process.getBuiltinModule("net");
  const tls=process.getBuiltinModule("tls");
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
  const reject=MODE==="destroy";
  let server,secureCount=0,callbacks=0,order=[],raw,client,body="",connected=false;
  let clientEnded=false,clientClosed=false,serverClosed=false,rawClosed=false,clientSawError=false;
  const done=()=>{
    if(!clientClosed||!serverClosed)return;
    result.connected=connected;
    result.body=body;
    result.alpn=client.alpnProtocol??null;
    result.serverAlpn=serverAlpn??null;
    result.protocol=clientProtocol;
    result.serverProtocol=serverProtocol;
    result.secureCount=secureCount;
    result.callbacks=callbacks;
    result.order=order;
    result.rawClosed=rawClosed;
    result.clientEnded=clientEnded;
    result.serverClosed=serverClosed;
    result.clientClosed=clientClosed;
    result.clientSawError=clientSawError;
    finish();
  };
  let serverAlpn=null,serverProtocol=null,clientProtocol=null;
  const onConnection=sock=>{
    raw=sock;
    order.push("connection");
    if(!(sock instanceof net.Socket))throw Error("not net.Socket");
    if(sock.server!==server)throw Error("wrong server");
    if(sock.pending)throw Error("pending accepted socket");
    if(sock.encrypted)throw Error("already encrypted");
    if(sock.remoteAddress!=="127.0.0.1")throw Error("wrong remote");
    if(typeof sock.remotePort!=="number"||!sock.remotePort)throw Error("wrong remotePort");
    if(typeof sock.localPort!=="number"||!sock.localPort)throw Error("wrong localPort");
    if(reject){
      server.close();
      sock.destroy();
      rawClosed=sock.destroyed;
      return;
    }
    server.close();
  };
  const options={key,cert,ALPNCallback:({protocols})=>{
    order.push("alpn");
    if(reject)throw Error("alpn in rejection");
    callbacks++;

    return protocols[0];
  }};
  server=tls.createServer(options);
  server.on("connection",onConnection);
  server.on("secureConnection",s=>{
    if(reject)throw Error("secureConnection in rejection");
    order.push("secure");
    secureCount++;
    if(s===raw)throw Error("expected separate encrypted socket");
    s.end("body");
    serverAlpn=s.alpnProtocol;
    serverProtocol=s.getProtocol();
    s.on("error",fail("server-tls"));
  });
  server.on("tlsClientError",e=>{if(!reject)fail("server-tlsClientError")(e)});
  server.on("error",fail("server"));
  server.on("close",()=>{serverClosed=true;done()});
  server.listen(0,"127.0.0.1",()=>{
    client=tls.connect({ca,servername:"localhost",host:"127.0.0.1",port:server.address().port,
      ALPNProtocols:["h2","http/1.1"]});
    client.on("error",e=>{if(reject){clientSawError=true;result.err=[e.name,e.code,e.message];order.push("error");}else fail("client")(e)});
    client.on("secureConnect",()=>{
      if(reject)throw Error("client secureConnect in rejection");
      connected=true;
      clientProtocol=client.getProtocol();
    });
    client.on("data",chunk=>{body+=chunk});
    client.on("end",()=>{clientEnded=true;if(reject)order.push("end");client.end();});
    client.on("close",()=>{clientClosed=true;done();});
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
  assert.ok(r.status===0 && line,"conn subprocess failed: "+r.status);
  return JSON.parse(JSON.parse(line).payload) as {
    connected:boolean;body:string;alpn:string|null;serverAlpn:string|null;protocol:string;
    serverProtocol:string;secureCount:number;callbacks:number;order:string[];
    rawClosed:boolean;clientEnded:boolean;serverClosed:boolean;clientClosed:boolean;
    clientSawError:boolean;
  };
}
try {
  for(const mode of ["normal","destroy"]) {
    writeFileSync(probe,script.replace("MODE",JSON.stringify(mode)));
    const ref=run(process.execPath,[probe]);
    assert.equal(ref.serverClosed,true);
    assert.equal(ref.clientClosed,true);
    if(mode==="normal"){
      assert.equal(ref.connected,true);
      assert.equal(ref.body,"body");
      assert.equal(ref.protocol,"TLSv1.3");
      assert.equal(ref.serverProtocol,"TLSv1.3");
      assert.equal(ref.alpn,"h2");
      assert.equal(ref.serverAlpn,"h2");
      assert.equal(ref.secureCount,1);
      assert.equal(ref.callbacks,1);
      assert.deepEqual(ref.order,["connection","alpn","secure"]);
      assert.equal(ref.clientEnded,true);
    }else{
      assert.equal(ref.secureCount,0);
      assert.equal(ref.callbacks,0);
      assert.deepEqual(ref.order,["connection","end","error"]);
      assert.equal(ref.rawClosed,true);
      assert.equal(ref.connected,false);
      assert.ok(ref.clientSawError && ref.clientEnded);
    }
    const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
    assert.deepEqual(actual,ref);
  }
  console.log(JSON.stringify({status:"PASS",cases:2}));
} finally {rmSync(dir,{recursive:true,force:true})}
