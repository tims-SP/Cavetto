// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir,userInfo} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0" || process.platform!=="linux") throw Error("Expected Node 24.24.0 on Linux node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-credentials-interop-"));
const probe = join(dir,"entry.cjs");
const username = userInfo().username;
const script = String.raw`'use strict';
const state={};
const capture=f=>{try{const value=f();return {ok:true,value};}catch(e){return {ok:false,name:e.name,code:e.code??null,errno:e.errno??null,syscall:e.syscall??null,message:e.message};}};
const ids={uid:process.getuid(),gid:process.getgid(),euid:process.geteuid(),egid:process.getegid()};
state.ids = capture(()=>({uid:process.getuid(),gid:process.getgid(),euid:process.geteuid(),egid:process.getegid()}));
state.argTypeErrors = capture(()=>{
  const results=[];
  for(const fn of ['setuid','setgid','seteuid','setegid']){
    const setter=process[fn];
    for(const [label,arg] of [['object',{}],['null',null],['boolean',true],['negative',-1],['fractional',1.5],['sentinel',4294967295],['overflow',4294967296],['large',4294967297]]){
      const r=capture(()=>setter(arg));
      results.push({fn,label,ok:r.ok,name:r.name,code:r.code,errno:r.errno,syscall:r.syscall,message:r.message});
    }
  }
  return results;
});
state.missingNames = capture(()=>{
  const results=[];
  for(const fn of ['setuid','setgid','seteuid','setegid']){
    const r=capture(()=>process[fn]('__cavetto_missing_cred__'));
    results.push({fn,ok:r.ok,name:r.name,code:r.code,errno:r.errno,syscall:r.syscall,message:r.message});
  }
  return results;
});
state.groupsMalformed = capture(()=>{
  const results=[];
  for(const value of [{},null,true,1.5,-1,2147483647,[-0],["__missing_group__"],[ids.gid,false]]){
    const r=capture(()=>process.setgroups(value));
    results.push({label:String(value),ok:r.ok,name:r.name,code:r.code,errno:r.errno,syscall:r.syscall,message:r.message});
  }
  return results;
});
state.groupsSparse = capture(()=>{
  const sparse=[];
  sparse[2]=ids.gid;
  const r=capture(()=>process.setgroups(sparse));
  return {ok:r.ok,name:r.name,code:r.code,errno:r.errno,syscall:r.syscall,message:r.message};
});
state.initgroupsInvalid = capture(()=>{
  const extra = (ids.gid === 2147483647) ? -1 : 2147483647;
  const r=capture(()=>process.initgroups(ids.uid, extra));
  return {ok:r.ok,name:r.name,code:r.code,errno:r.errno,syscall:r.syscall,message:r.message,extra};
});
state.sameCurrent = capture(()=>{
  const results=[];
  for(const fn of ['setuid','setgid','seteuid','setegid']){
    const setter=process[fn];
    const id = fn.includes('gid') ? ids.gid : ids.uid;
    const r=capture(()=>setter(id));
    results.push({fn,kind:'number',ok:r.ok,name:r.name,code:r.code,errno:r.errno,syscall:r.syscall,message:r.message});
    if(fn.includes("uid")){
      const n=capture(()=>setter(${JSON.stringify(username)}));
      results.push({fn,kind:'name',ok:n.ok,name:n.name,code:n.code,errno:n.errno,syscall:n.syscall,message:n.message});
    }
  }
  const g=capture(()=>process.setgroups([]));
  results.push({fn:'setgroups',kind:'empty',ok:g.ok,name:g.name,code:g.code,errno:g.errno,syscall:g.syscall,message:g.message});
  const own=capture(()=>process.setgroups([ids.gid,ids.gid]));
  results.push({fn:'setgroups',kind:'own',ok:own.ok,name:own.name,code:own.code,errno:own.errno,syscall:own.syscall,message:own.message});
  const ig=capture(()=>process.initgroups(ids.uid,ids.gid));
  results.push({fn:'initgroups',kind:'own',ok:ig.ok,name:ig.name,code:ig.code,errno:ig.errno,syscall:ig.syscall,message:ig.message});
  return results;
});

state.denied = capture(()=>{
  const results=[];
  for(const fn of ['setuid','setgid','seteuid','setegid']){
    const id = fn.includes('gid') ? ids.gid : ids.uid;
    const r=capture(()=>process[fn](id));
    results.push({fn,ok:r.ok,name:r.name,code:r.code,errno:r.errno,syscall:r.syscall,message:r.message});
  }
  const g=capture(()=>process.setgroups([ids.gid,ids.gid]));
  results.push({fn:'setgroups',ok:g.ok,name:g.name,code:g.code,errno:g.errno,syscall:g.syscall,message:g.message});
  const ig=capture(()=>process.initgroups(ids.uid,ids.gid));
  results.push({fn:'initgroups',ok:ig.ok,name:ig.name,code:ig.code,errno:ig.errno,syscall:ig.syscall,message:ig.message});
  return results;
});
state.finalIds = capture(()=>({uid:process.getuid(),gid:process.getgid(),euid:process.geteuid(),egid:process.getegid()}));
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string,args:string[],cwd:string,extraEnv:Record<string,string>):ProbeResult {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1",...extraEnv}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
interface ProbeResult {
  ids: {ok:boolean;value:unknown};
  finalIds: {ok:boolean;value:unknown};
  denied: {ok:boolean;value:Array<{fn:string;ok:boolean;code?:string}>};
  sameCurrent: {ok:boolean;value:Array<{fn:string;kind:string;ok:boolean}>};
}
function checkDenied(p:ProbeResult):void{
  const keys=["setuid","setgid","seteuid","setegid","setgroups","initgroups"];
  assert.ok(p.denied.ok);
  assert.deepEqual(p.denied.value.map(e=>e.fn),keys);
  for(const e of p.denied.value){
    assert.equal(e.ok,false);
    assert.equal(e.code,"EACCES");
  }
  assert.ok(p.ids.ok && p.finalIds.ok);
  assert.deepEqual(p.finalIds.value,p.ids.value);
}
try{
  writeFileSync(probe,script);
  const allowEnv={BENCH_CREDENTIALS:"1"};
  const refAllow=run(process.execPath,[probe],dir,allowEnv);
  const actAllow=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir,allowEnv);
  assert.deepEqual(actAllow,refAllow);
  const denyEnv={BENCH_CREDENTIALS:"0"};
  assert.ok(refAllow.sameCurrent.ok);
  const sameId = refAllow.sameCurrent.value.filter(r=>r.kind==="number" || r.kind==="name");
  assert.equal(sameId.length,6);
  assert.ok(sameId.every(r=>r.ok));
  const actDeny=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir,denyEnv);
  checkDenied(actDeny);
  console.log(JSON.stringify({status:"PASS",reference:process.version,denied:actDeny.denied.value.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
