// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0")throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-provider-"));
const probe=join(dir,"provider.cjs");
const script=String.raw`{
  const c=process.getBuiltinModule("crypto");
  const descriptor=Object.getOwnPropertyDescriptor(c,"fips");
  const warnings=[];
  process.on("warning",w=>warnings.push([w.name,w.code,w.message]));
  if(SET_FIRST)c.fips=0;
  const states=[c.getFips(),c.fips,c.setFips(0),c.setFips(false),c.setFips(),c.fips];
  c.fips=false;
  const flags=[descriptor.configurable,descriptor.enumerable,c.setFips.length,c.setEngine.length];
  function failure(run) {
    try {run();return null;} catch(e) {return [e.name,e.code,e.message];}
  }
  const invalid=[[null],[123],["dummy","bad"],["dummy",{}]].map(args=>failure(()=>c.setEngine(...args)));
  const unavailable=typeof cavettoEmit==="function"?[
    failure(()=>c.setFips(1)),failure(()=>{c.fips=true}),failure(()=>c.setEngine("dummy",0)),c.getFips()
  ]:null;
  process.nextTick(()=>{
    const line=JSON.stringify({status:"PASS",states,flags,warnings,invalid,unavailable});
    if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  });
}`;
function run(command:string,args:string[]){
  const r=spawnSync(command,args,{encoding:"utf8",timeout:8000,env:{...process.env,BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(-450));
  return JSON.parse(line);
}
try {
  for(const setFirst of [false,true]){
    writeFileSync(probe,script.replace("SET_FIRST",String(setFirst)));
    const reference=run(process.execPath,[probe]);
    const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
    assert.equal(reference.warnings.length,1);
    assert.equal(reference.warnings[0][1],"DEP0093");
    const noFips=["Error","ERR_CRYPTO_FIPS_UNAVAILABLE","Cannot set FIPS mode in a non-FIPS build."];
    const noEngine=["Error","ERR_CRYPTO_CUSTOM_ENGINE_NOT_SUPPORTED","Custom engines not supported by this OpenSSL"];
    assert.deepEqual(actual,{...reference,unavailable:[noFips,noFips,noEngine,0]});
  }
  console.log(JSON.stringify({status:"PASS",warnings:2,provider:"non-FIPS",customEngines:false}));
} finally {rmSync(dir,{recursive:true,force:true});}
