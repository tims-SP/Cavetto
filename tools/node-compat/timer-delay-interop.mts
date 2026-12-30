// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-timer-delay-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
async function run(){
  const warnings=[];
  const results={warnings,delays:[],order:[]};
  process.on('warning',w=>{warnings.push([w.name,w.message]);results.order.push('warning');});
  for(const delay of [undefined,0,null,0.3,1.9,'2',-0.5,-2,NaN,'bad',2147483647.5,Infinity,Infinity]){
    const handle=setTimeout(()=>{},delay);
    results.delays.push(handle._idleTimeout);
    clearTimeout(handle);
  }
  results.cleared=[];
  for(const schedule of [setTimeout,setInterval]){
    const timer=schedule(()=>{},5000);
    const id=String(timer);
    for(const key of ['0'+id,' '+id,id+'e0',id]){
      clearTimeout(key);
      results.cleared.push(timer._destroyed);
    }
    clearInterval(timer);
    const numeric=schedule(()=>{},5000);
    clearInterval(+numeric);
    results.cleared.push(numeric._destroyed);
    clearTimeout(numeric);
  }
  results.order.push('sync');
  await new Promise(done=>setImmediate(done));
  results.order.push('immediate');
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(results)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
}
run().catch(err=>{
  const answer=JSON.stringify({status:"FAIL",payload:String(err&&err.stack||err)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
  process.exitCode=1;
});`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1600));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.equal(ref.warnings.length,5);
  assert.deepEqual(ref.cleared,[false,false,false,true,true,false,false,false,true,true]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",keys:Object.keys(ref)}));
}finally{rmSync(dir,{recursive:true,force:true})}
