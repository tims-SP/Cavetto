// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {build} from "esbuild";
import config from "./build.cjs";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-http2-duplex-interop-"));
const app=join(dir,"app");
const probe=join(dir,"entry.cjs");

const handoff=String.raw`
  globalThis.__cavettoReceive=require("./standalone-entry.ts").onIdle;
  const pending=JSON.stringify({status:"OFFICIAL_BODY_DONE"});
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",pending],["insert",1,2,null]]));
`;
function scenario(promisified:boolean){return String.raw`'use strict';
const http2=require("node:http2");
const fs=require("node:fs");
const {duplexPair}=require("node:stream");
let result=null;
process.on("exit",code=>{
  if(!result||code)throw Error("missing I/O completion");
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["text",2,result]]));
  else console.log("result="+result);
});
function remember(state){
  result=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
}

try{
  const refSample="cavetto-http2-duplex-payload\n";
  fs.writeFileSync("existing.txt",refSample);
  const server=http2.createServer();
  const state={requests:0,statuses:[],datas:[],ends:0,missingStatus:null,missingCode:null,missingBody:null,fileMatch:true};
  server.on("stream",(stream,headers)=>{
    if(headers[":path"]==="/missing.txt"){
      stream.respondWithFile("missing.txt",{":status":200},{
        onError(err){
          state.missingCode=err.code;
          stream.respond({":status":404});
          stream.end("missing");
        }
      });
    }else{
      stream.respondWithFile("existing.txt");
    }
  });
  const [clientSide,serverSide]=duplexPair();
  server.emit("connection",serverSide);
  const options={createConnection:()=>clientSide};
  const usePromise=${promisified};
  const connect=usePromise ? require("node:util").promisify(http2.connect) : http2.connect;
  let client=connect("http://localhost:80",options);
  function request(path,onDone){
    const req=client.request({":path":path});
    req.on("response",(headers)=>{
      if(path==="/missing.txt")state.missingStatus=headers[":status"];
      else state.statuses.push(headers[":status"]);
    });
    req.setEncoding("utf8");
    let data="";
    req.on("data",(chunk)=>{data+=chunk;});
    req.on("end",()=>{
      if(path==="/missing.txt")state.missingBody=data;
      else{
        state.requests++;
        state.datas.push(data===refSample);
        state.ends++;
        if(data!==refSample)state.fileMatch=false;
      }
      onDone();
    });
    req.end();
  }
  function finish(){
    clientSide.destroy();
    clientSide.end();
    remember(state);
  }
  if (usePromise) {
    client.then(session=>{
      client=session;
      state.connected=!session.connecting;
      requestNext(0);
    },err=>remember({error:String(err)}));
  } else {
    requestNext(0);
  }
  function requestNext(i){
    if(i>=4){
      request("/missing.txt",()=>{
        finish();
      });
    }else{
      request("/existing.txt",()=>requestNext(i+1));
    }
  }
}catch(err){remember({error:String(err)});}
const watchdog=setTimeout(()=>{throw Error("http2-duplex-interop watchdog timeout");},60000);
watchdog.unref();`;}

function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}

try{
  const results=[];
  for (const promisified of [false,true]) {
    const script=scenario(promisified);
    writeFileSync(probe,script);
    const ref=run(process.execPath,[probe],dir);
    await build({...config.base,outfile:probe,plugins:[config.app],stdin:{resolveDir:import.meta.dirname,contents:handoff+script}});
    const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,app],dir);
    assert.equal(ref.requests,4);
    assert.deepEqual(ref.statuses,[200,200,200,200]);
    assert.deepEqual(ref.datas,[true,true,true,true]);
    assert.equal(ref.ends,4);
    assert.equal(ref.missingStatus,404);
    assert.equal(ref.missingCode,"ENOENT");
    assert.equal(ref.missingBody,"missing");
    assert.equal(ref.fileMatch,true);
    assert.deepEqual(actual,ref);
    if (promisified) assert.equal(ref.connected,true);
    results.push(ref);
  }
  const ref=results[0];
  console.log(JSON.stringify({status:"PASS",promisified:results[1].connected,requests:ref.requests,statuses:ref.statuses,ends:ref.ends,missingStatus:ref.missingStatus,missingCode:ref.missingCode,missingBody:ref.missingBody}));
}finally{rmSync(dir,{recursive:true,force:true})}
