// Spec: docs/specs/node-compat.md
// Compare TLS the two public Finished getters with an external Node client.
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {createHash} from "node:crypto";
import * as tls from "node:tls";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-finished-peer-"));
const probe=join(dir,"finished-peer.cjs");
// The native host and guest share the same installed localhost identity.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultCA=read(join(keys,"ca1-cert.pem"));
writeFileSync(probe,`{
  const tls=process.getBuiltinModule("tls");
  const cert=${JSON.stringify(defaultCert)};
  const key=${JSON.stringify(read(defaultKeyPath))};

  const native=typeof cavettoEmit==="function";
  const crypto=process.getBuiltinModule("crypto");
  const versions=[];
  const server=tls.createServer({cert,key},socket=>{
        const local=Buffer.from(socket.getFinished()??"");
        const peer=Buffer.from(socket.getPeerFinished()??"");
        if(local.length===0||peer.length===0)throw Error("empty finished output");
        const digest=crypto.createHash("sha256").update(local).digest("hex")+"|"+crypto.createHash("sha256").update(peer).digest("hex");
        versions.push(socket.getProtocol());
        socket.resume();
        socket.end(digest);
        if(versions.length===2)server.close(()=>{
          const line=JSON.stringify({status:"PASS",payload:JSON.stringify(versions)});
          if(native)cavettoEmit(JSON.stringify([["text",2,line]]));
          else console.log("result="+line);
        });
  });
  server.listen(0,"127.0.0.1",()=>{
    const port=server.address().port;
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",JSON.stringify({status:"LISTENING",port})],["insert",1,2,null]]));
    else console.log("listening="+port);
  });
}`);
async function handshakes(port:number){
  const result:boolean[]=[];
  for(const version of ["TLSv1.2","TLSv1.3"] as const){
    result.push(await new Promise<boolean>((resolve,reject)=>{
      let expected="",reply="";
      const socket=tls.connect({host:"127.0.0.1",port,ca:defaultCA,servername:"localhost",
        minVersion:version,maxVersion:version,rejectUnauthorized:true});
      socket.setTimeout(4000,()=>socket.destroy(Error("TLS timeout")));
      socket.on("error",reject);
      socket.once("secureConnect",()=>{
        const local=socket.getFinished(),peer=socket.getPeerFinished();
        if(!local?.length||!peer?.length)return socket.destroy(Error("missing Finished"));
        const digest=(value:Buffer)=>createHash("sha256").update(value).digest("hex");
        expected=digest(peer)+"|"+digest(local);
      });
      socket.on("data",chunk=>{
        reply+=chunk.toString("ascii");
        if(reply.length>129)socket.destroy(Error("invalid response"));
      });
      socket.once("close",()=>resolve(expected.length===129&&reply===expected));
    }));
  }
  return result;
}
async function launch(command:string,args:string[]){
  const child=spawn(command,args,{cwd:dir,env:{...process.env,BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",
    BENCH_HOST_CA:defaultCA,BENCH_REPORT_LISTEN:"1",BENCH_SERVER_CERT:defaultCert,BENCH_SERVER_KEY:read(defaultKeyPath)}});
  const timer=setTimeout(()=>child.kill("SIGKILL"),15000);
  try{
    let out="";
    child.stderr.resume();
    const clients=new Promise<boolean[]>((resolve,reject)=>{
      let started=false;
      child.stdout.on("data",(chunk:Buffer)=>{
        out+=chunk.toString();
        const match=out.match(/^listening=(\d+)$/m);
        if(!started&&match){
          started=true;
          resolve(handshakes(Number(match[1])));
        }
      });
      child.once("close",()=>{if(!started)reject(Error("server failed to listen"))});
    });
    const closed=new Promise<void>((resolve,reject)=>{
      child.once("error",reject);
      child.once("close",code=>code===0?resolve():reject(Error("server exit "+code)));
    });
    const [matches]=await Promise.all([clients,closed]);
    const line=out.match(/^result=(.*)$/m)?.[1];
    assert.ok(line);
    const result=JSON.parse(line);
    assert.equal(result.status,"PASS");
    return {matches,server:JSON.parse(result.payload)};
  }finally{
    clearTimeout(timer);
    if(child.exitCode===null)child.kill("SIGKILL");
  }
}
try{
  const reference=await launch(process.execPath,[probe]);
  assert.deepEqual(reference.matches,[true,true]);
  assert.deepEqual(reference.server,["TLSv1.2","TLSv1.3"]);
  const host=await launch(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(host,reference);
  console.log(JSON.stringify({status:"PASS",cases:2}));
}finally{rmSync(dir,{recursive:true,force:true})}
