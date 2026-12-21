// Spec: docs/specs/node-compat.md
// Compare TLS trace opt-in from real loopback handshakes across an independent
// Node server running in a worker thread.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {once} from "node:events";
import {Worker} from "node:worker_threads";

const [, ,exe,source]=process.argv;
if(!exe || !source || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0 source");
const keys=resolve(source,"test/fixtures/keys");
const read=(path:string)=>readFileSync(path,"utf8");
const dir=mkdtempSync(join(tmpdir(),"cavetto-trace-"));
const probe=join(dir,"trace.cjs");
// Single default identity anchored in an explicit test CA.
const defaultCert=read(join(keys,"non-trusted-leaf-from-intermediate-cert.pem"))+"\n"+read(join(keys,"non-trusted-intermediate-ca.pem"));
const defaultKeyPath=join(keys,"non-trusted-leaf-from-intermediate-key.pem");
const defaultKey=read(defaultKeyPath);
const defaultCA=read(join(keys,"ca1-cert.pem"));

// Independent TLS server in a worker; Node's builtin tls listens on a loopback
// ephemeral port and writes "done" immediately at handshake.
const serverWorkerSource=String.raw`{
  const {workerData,parentPort}=require("node:worker_threads");
  const tls=require("node:tls");
  const server=tls.createServer({cert:workerData.cert,key:workerData.key},s=>s.end("done"));
  server.on("error",e=>{parentPort.postMessage({error:String(e&&e.code||e&&e.message||e)});});
  server.listen(0,"127.0.0.1",()=>{parentPort.postMessage({port:server.address().port});});
}`;

const script=String.raw`{
  const tls=process.getBuiltinModule("tls");
  const native=typeof cavettoEmit==="function";
  const ca=${JSON.stringify(defaultCA)};
  const port=Number(process.env.BENCH_PORT);
  const mode=MODE;
  let received=false,hello=false;
  let bytesAtEnable=-1;
  if(native)process.stderr.write=chunk=>{
    received ||= /Received (TLS )?Record/.test(String(chunk));
    hello ||= /ClientHello/.test(String(chunk));
    return true;
  };
  const result={};
  const fail=where=>e=>{throw new Error(where+": "+(e&&e.code||e&&e.message||e))};
  const finish=()=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(result)});
    if(native)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const s=tls.connect({host:"127.0.0.1",port,ca,servername:"localhost"},()=>{
    if(mode==="queued"){
      // Keep the JS turn occupied while the independent peer sends its reply.
      const until=Date.now()+80;
      while(Date.now()<until){}
    }
    if(mode==="late"||mode==="queued"){
      bytesAtEnable=s.bytesRead;
      result.repeated=s.enableTrace()===undefined && s.enableTrace()===undefined;
    }
  });
  if(mode==="queued")s.read(0);
  s.on("error",fail("client"));
  let data="";
  s.on("data",chunk=>{data+=chunk});
  s.on("end",()=>s.end());
  s.on("close",()=>{
    result.body=data;
    if(mode==="late"||mode==="queued")result.bytesAtEnable=bytesAtEnable;
    result.closed=s.enableTrace()===null;
    result.received=received;
    result.hello=hello;
    finish();
  });
}`;

function run(mode:string,command:string,args:string[],port:number) {
  writeFileSync(probe,script.replace("MODE",JSON.stringify(mode)));
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:20000,
    env:{...process.env,BENCH_PORT:String(port),BENCH_DENY:"0",BENCH_OFFICIAL_LISTEN:"0",BENCH_HOST_CA:defaultCA}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??"trace subprocess failed: "+r.status+" "+r.stderr.slice(-256));
  const result=JSON.parse(JSON.parse(line).payload) as {body:string;closed:boolean;received:boolean;hello:boolean;repeated?:boolean;bytesAtEnable?:number};
  if(command===process.execPath){
    result.received=(mode==="late"||mode==="queued") ? /NewSessionTicket|Received (TLS )?Record/.test(r.stderr) : /Received (TLS )?Record/.test(r.stderr);
    result.hello=/ClientHello/.test(r.stderr);
  }
  return result;
}

const worker=new Worker(serverWorkerSource,{eval:true,workerData:{key:defaultKey,cert:defaultCert}});
try {
  const [msg]=await once(worker,"message",{signal:AbortSignal.timeout(10000)}) as [{port?:number;error?:string}];
  if(msg.error) throw Error("server worker: "+msg.error);
  const port=msg.port;
  assert.ok(typeof port==="number" && port>0);
  const modes=["queued","late","off"];
  for(const mode of modes) {
    const ref=run(mode,process.execPath,[probe],port);
    assert.equal(ref.body,"done");
    assert.equal(ref.closed,true);
    assert.equal(ref.received,mode!=="off");
    assert.equal(ref.hello,false);
    if(mode==="late"||mode==="queued"){
      assert.equal(ref.repeated,true);
      assert.equal(ref.bytesAtEnable,0,mode+" client bytesRead before enableTrace");
    }
    const actual=run(mode,resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],port);
    assert.deepEqual(actual,ref,mode);
  }
  console.log(JSON.stringify({status:"PASS",cases:modes.length}));
} finally {
  await worker.terminate();
  rmSync(dir,{recursive:true,force:true});
}
