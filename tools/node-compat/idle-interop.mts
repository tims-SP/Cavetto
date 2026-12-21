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
const dir=mkdtempSync(join(tmpdir(),"cavetto-idle-io-interop-"));
const app=join(dir,"app");
const probe=join(dir,"entry.cjs");

const handoff=String.raw`
  globalThis.__cavettoReceive=require("./standalone-entry.ts").onIdle;
  const pending=JSON.stringify({status:"OFFICIAL_BODY_DONE"});
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",pending],["insert",1,2,null]]));
`;
const script=String.raw`'use strict';
const fs=require("node:fs");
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
  const refSample="cavetto-idle-io-payload\n";
  fs.writeFileSync("existing.txt",refSample);
  const sync=fs.readFileSync("existing.txt","utf8");
  const state={syncExisting:sync===refSample,syncMissing:null,syncMissingCode:null,syncMissingType:null,asyncExisting:null,asyncMissing:null};
  try{
    fs.readFileSync("missing.txt","utf8");
    state.syncMissing=false;
  }catch(err){
    state.syncMissing=true;
    state.syncMissingCode=err.code;
    state.syncMissingType=String(err&&err.constructor&&err.constructor.name);
  }
  let asyncCallbackAfterRegistration=false;
  let registered=false;
  fs.readFile("existing.txt",(err,data)=>{
    asyncCallbackAfterRegistration=registered;
    if(err){state.asyncExisting=false;}else{state.asyncExisting=data.toString()===refSample;}
    const log=[];
    fs.readFile("missing.txt",(err2,data2)=>{
      if(err2){
        log.push({error:true,code:err2.code,isError:err2 instanceof Error,hasMessage:typeof err2.message==="string"&&err2.message.length>0});
      }else{
        log.push({error:false,data:data2.toString()});
      }
      process.nextTick(()=>{
        log.push("tick");
        state.asyncMissing=log;
        if(!asyncCallbackAfterRegistration)throw Error("async callback ran synchronously");
        remember(state);
      });
    });
  });
  registered=true;
}catch(err){remember({error:String(err)});}
const watchdog=setTimeout(()=>{throw Error("idle-interop watchdog timeout");},60000);
watchdog.unref();`;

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
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  await build({...config.base,outfile:probe,plugins:[config.app],stdin:{resolveDir:import.meta.dirname,contents:handoff+script}});
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,app],dir);
  assert.equal(ref.syncExisting,true);
  assert.equal(ref.syncMissing,true);
  assert.equal(ref.syncMissingCode,"ENOENT");
  assert.equal(ref.syncMissingType,"Error");
  assert.equal(ref.asyncExisting,true);
  assert.equal(ref.asyncMissing[1],"tick");
  assert.equal(ref.asyncMissing[0].error,true);
  assert.equal(ref.asyncMissing[0].code,"ENOENT");
  assert.equal(ref.asyncMissing[0].isError,true);
  assert.equal(ref.asyncMissing[0].hasMessage,true);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",syncExisting:ref.syncExisting,asyncExisting:ref.asyncExisting,syncMissingCode:ref.syncMissingCode,asyncMissing:ref.asyncMissing}));
}finally{rmSync(dir,{recursive:true,force:true})}

