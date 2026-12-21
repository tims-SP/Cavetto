// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected Node 24.24.0 and node_async");
const dir = mkdtempSync(join(tmpdir(),"cavetto-file-gc-"));
const probe = join(dir,"handles.cjs");
const script = String.raw`{
  const guest=typeof cavettoEmit==="function";
  const fs=process.getBuiltinModule("fs");
  const turn=()=>new Promise(resolve=>setImmediate(resolve));
  const send=state=>cavettoEmit(JSON.stringify([["text",2,JSON.stringify(state)]]));
  if(guest)cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","","pending"],["insert",1,2,null]]));
  async function run(){
    if(guest && typeof globalThis.gc!=="undefined")throw Error("Unexpected public gc");
    const warnings=[];
    process.on("warning",warning=>warnings.push(warning));
    fs.writeFileSync("owned","data");
    const retained=await fs.promises.open("owned");
    const explicit=await fs.promises.open("owned");
    await explicit.close();
    const ids=[];
    async function forget(){
      const h=await fs.promises.open("owned");
      ids.push(h.fd);
    }
    await forget();
    await forget();
    for(let i=1;i<=12 && warnings.length<3;i++){
      await turn();
      if(guest)send({status:"OFFICIAL_BODY_DONE",gcSequence:i});
      else globalThis.gc();
      await turn();
    }
    await turn();
    const closed=ids.map(fd=>{
      try{fs.fstatSync(fd);return "open"}catch(e){return e.code}
    });
    const warned=ids.map(fd=>warnings.filter(w=>w.message==="Closing file descriptor "+fd+" on garbage collection").length);
    const deprecated=warnings.filter(w=>w.code==="DEP0137").length;
    const read=await retained.readFile("utf8");
    await retained.close();
    return {closed,warned,deprecated,total:warnings.length,read};
  }
  run().then(value=>{
    const result={status:"PASS",payload:JSON.stringify(value)};
    if(guest)send(result);
    else console.log("result="+JSON.stringify(result));
  },err=>{throw err});
}`;
function run(cmd:string,args:string[]){
  const r=spawnSync(cmd,args,{cwd:dir,timeout:15000,encoding:"utf8",
    env:{...process.env,BENCH_EXPOSE_GC:"1",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,["--expose-gc","--no-warnings",probe]);
  assert.deepEqual(ref,{closed:["EBADF","EBADF"],warned:[1,1],deprecated:1,total:3,read:"data"});
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",...actual}));
}finally{rmSync(dir,{recursive:true,force:true})}
