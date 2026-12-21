// Spec: docs/specs/node-compat.md
// Compare TLS ALPN callback interop from real loopback handshakes.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-alpn-"));
const probe=join(dir,"alpn.cjs");
// Single default identity anchored in an explicit test CA.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultKey=read(defaultKeyPath);
const defaultCA=read(join(keys,"ca1-cert.pem"));
const script=String.raw`{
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
  const writeEarly=MODE==="write";
  let server,secureCount=0,callbackSync=false,inCallback=false,helloSocket,callbacks=0,clientProtocol=null;
  let client,body="",connected=false,clientEnded=false,clientClosed=false,serverClosed=false;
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
    result.callbackSync=callbackSync;
    result.clientEnded=clientEnded;
    result.serverClosed=serverClosed;
    result.clientClosed=clientClosed;
    finish();
  };
  let serverAlpn=null,serverProtocol=null;
  const onSecure=s=>{
    secureCount++;
    if(s!==helloSocket)throw Error("different socket");
    serverAlpn=s.alpnProtocol;
    serverProtocol=s.getProtocol();
    s.on("error",fail("server-tls"));
    server.close();
  };
  const options={key,cert,ALPNCallback:function({protocols}){
    if(inCallback)throw Error("reentrant callback");
    inCallback=true;
    if(!this||typeof this.write!=="function")throw Error("no socket in callback");
    helloSocket=this;
    const callback=error=>{
      if(error)throw error;
      callbackSync ||= inCallback;
      callbacks++;
    };
    if(writeEarly){
      this.write("early",callback);
      this.end("late",callback);
    }else this.end(callback);
    inCallback=false;
    return protocols[0];
  }};
  server=tls.createServer(options);
  server.on("secureConnection",onSecure);
  server.on("tlsClientError",fail("server-tlsClientError"));
  server.on("error",fail("server"));
  server.listen(0,"127.0.0.1",()=>{
    client=tls.connect({ca,servername:"localhost",host:"127.0.0.1",port:server.address().port,
      ALPNProtocols:["h2","http/1.1"]});
    client.on("error",fail("client"));
    client.on("secureConnect",()=>{
      connected=true;
      clientProtocol=client.getProtocol();
    });
    client.on("data",chunk=>{body+=chunk});
    client.on("end",()=>{clientEnded=true;client.end();});
    client.on("close",()=>{clientClosed=true;done();});
    server.on("close",()=>{serverClosed=true;done();});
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
  assert.ok(r.status===0 && line,"alpn subprocess failed: "+r.status);
  return JSON.parse(JSON.parse(line).payload) as {
    connected:boolean;body:string;alpn:string|null;serverAlpn:string|null;protocol:string;
    serverProtocol:string;secureCount:number;callbacks:number;callbackSync:boolean;
    clientEnded:boolean;serverClosed:boolean;clientClosed:boolean;
  };
}
try {
  for(const mode of ["write","end"]) {
    writeFileSync(probe,script.replace("MODE",JSON.stringify(mode)));
    const ref=run(process.execPath,[probe]);
    assert.equal(ref.serverProtocol,"TLSv1.3");
    assert.equal(ref.connected,true);
    assert.equal(ref.body,mode==="write"?"earlylate":"");
    assert.equal(ref.protocol,"TLSv1.3");
    assert.equal(ref.alpn,"h2");
    assert.equal(ref.serverAlpn,"h2");
    assert.equal(ref.secureCount,1);
    assert.equal(ref.callbacks,mode==="write"?2:1);
    assert.equal(ref.callbackSync,false);
    assert.equal(ref.clientEnded,true);
    assert.equal(ref.serverClosed,true);
    assert.equal(ref.clientClosed,true);
    const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
    assert.deepEqual(actual,ref);
  }
  console.log(JSON.stringify({status:"PASS",cases:2}));
} finally {rmSync(dir,{recursive:true,force:true})}
