// Spec: docs/specs/node-compat.md
// Compare TLS ticket sharing, rotation and restoration with an external Node client.
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import * as tls from "node:tls";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-ticket-rotation-"));
const probe=join(dir,"ticket-rotation.cjs");
// The native host and guest share the same installed localhost identity.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultCA=read(join(keys,"ca1-cert.pem"));
writeFileSync(probe,`{
  const tls=process.getBuiltinModule("tls");
  const cert=${JSON.stringify(defaultCert)};
  const key=${JSON.stringify(read(defaultKeyPath))};

  const native=typeof cavettoEmit==="function";
  const first=tls.createServer({cert,key});
  const second=tls.createServer({cert,key,ticketKeys:first.getTicketKeys()});
  const handshakes=[];
  let ready=0;
  for(const server of [first,second]){
    server.on("secureConnection",socket=>{
      handshakes.push([server===first,socket.isSessionReused()]);
      if(handshakes.length===2)second.setTicketKeys(process.getBuiltinModule("crypto").randomBytes(48));
      if(handshakes.length===3)second.setTicketKeys(first.getTicketKeys());
      socket.resume();
      socket.end(String(second.address().port));
      if(handshakes.length===4){
        first.close();
        second.close(()=>{
          const line=JSON.stringify({status:"PASS",payload:JSON.stringify(handshakes)});
          if(native)cavettoEmit(JSON.stringify([["text",2,line]]));
          else console.log("result="+line);
        });
      }
    });
    server.listen(0,"127.0.0.1",()=>{
      if(++ready!==2)return;
      const port=first.address().port;
      if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",JSON.stringify({status:"LISTENING",port})],["insert",1,2,null]]));
      else console.log("listening="+port);
    });
  }
}`);
async function dial(port:number,ca:string,session?:Buffer):Promise<{reused:boolean,session:Buffer,nextPort:number}>{
  return await new Promise<{reused:boolean,session:Buffer,nextPort:number}>((resolve,reject)=>{
    let settled=false,reused=false;
    let sessionEvent:Buffer|undefined;
    let raw=Buffer.alloc(0);
    let socket:tls.TLSSocket|undefined;
    const finish=(err?:unknown,result?:{reused:boolean,session:Buffer,nextPort:number})=>{
      if(settled){
        return;
      }
      settled=true;
      clearTimeout(timer);
      if(socket){
        socket.removeAllListeners();
        socket.destroy();
      }
      if(err!==undefined){
        if(err instanceof Error){
          reject(new Error(err.message));
        }else{
          reject(new Error("connection failed"));
        }
        return;
      }
      resolve(result as {reused:boolean,session:Buffer,nextPort:number});
    };
    const timer=setTimeout(()=>{
      finish(new Error("tls timeout"));
    },4000);
    try{
      socket=tls.connect({
        host:"127.0.0.1",
        port,
        ca,
        servername:"localhost",
        minVersion:"TLSv1.3",
        maxVersion:"TLSv1.3",
        rejectUnauthorized:true,
        ...(session===undefined?{}:{session})
      });
      socket.once("secureConnect",()=>{reused=socket?.isSessionReused()===true});
      socket.on("session",(value:Buffer)=>{
        if(sessionEvent===undefined){
          sessionEvent=Buffer.from(value);
        }
      });
      socket.on("data",(chunk:Buffer)=>{
        if(raw.length>64){
          finish(new Error("invalid server response"));
          return;
        }
        raw=Buffer.concat([raw,chunk]);
        if(raw.length>64){
          finish(new Error("invalid server response"));
        }
      });
      socket.on("error",(err:Error)=>{
        finish(err);
      });
      socket.on("close",()=>{
        if(settled){
          return;
        }
        const text=raw.toString("ascii");
        if(!/^[0-9]+$/.test(text)){
          finish(new Error("missing next port"));
          return;
        }
        const nextPort=Number(text);
        if(!Number.isSafeInteger(nextPort)||nextPort<=0||nextPort>65535){
          finish(new Error("invalid next port"));
          return;
        }
        const captured=sessionEvent ?? (reused&&session!==undefined?Buffer.from(session):undefined);
        if(captured===undefined){
          finish(new Error("missing session"));
          return;
        }
        finish(undefined,{reused,session:captured,nextPort});
      });
    }catch(err){
      finish(err);
    }
  });
}

async function handshakes(port:number){
  const first=await dial(port,defaultCA);
  const result=[first.reused];
  // Always offer the original ticket, including after a full handshake.
  for(let i=0;i<3;i++){
    const next=await dial(first.nextPort,defaultCA,first.session);
    assert.equal(next.nextPort,first.nextPort);
    result.push(next.reused);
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
    const [reuse]=await Promise.all([clients,closed]);
    const line=out.match(/^result=(.*)$/m)?.[1];
    assert.ok(line);
    const result=JSON.parse(line);
    assert.equal(result.status,"PASS");
    return {reuse,server:JSON.parse(result.payload)};
  }finally{
    clearTimeout(timer);
    if(child.exitCode===null)child.kill("SIGKILL");
  }
}
try{
  const reference=await launch(process.execPath,[probe]);
  assert.deepEqual(reference.reuse,[false,true,false,true]);
  assert.deepEqual(reference.server,[[true,false],[false,true],[false,false],[false,true]]);
  const host=await launch(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(host,reference);
  console.log(JSON.stringify({status:"PASS",cases:4,reuse:host.reuse}));
}finally{rmSync(dir,{recursive:true,force:true})}
