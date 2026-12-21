// Spec: docs/specs/node-compat.md
// Check readfile-flags interop on the public API.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-readfile-flags-"));
const probe=join(dir,"path.cjs");
const script=String.raw`{
  const fs=process.getBuiltinModule("fs");
  const report=payload=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
    if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  async function compare(){
    const trace=[];
    const callback=(path,o)=>new Promise((resolve,reject)=>fs.readFile(path,o,(err,b)=>err?reject(err):resolve(b)));
    const reads=[(p,o)=>fs.readFileSync(p,o),callback,(p,o)=>fs.promises.readFile(p,o)];
    for(const [i,read] of reads.entries()){
      const p="file"+i;
      const r=await read(p,Object.freeze({flag:"a+",encoding:"utf8"}));
      trace.push(r);
      trace.push(fs.statSync(p).mode&511);
      try{await read(p,{flag:"ax+"});}catch(e){trace.push(e.code);}
      fs.writeFileSync(p,"value");
      const b=await read(p,{flag:"a+",buffer:Buffer.alloc(10)});
      trace.push(b.toString());
      const w=await read(p,{flag:"w+"});
      trace.push(w.length);
      trace.push(fs.statSync(p).size);
      for(const flag of ["invalid",1.5,2**32]){
        try{await read(p,{flag})}catch(e){trace.push([e.code,e.message])}
      }
    }
    return trace;
  }
  compare().then(report,e=>report({failure:String(e),stack:e.stack}));
}`;
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:12000,
    env:{...process.env,BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(-640));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe]);
  assert.equal(ref.failure,undefined,JSON.stringify(ref));
  assert.equal(ref.length,27);
  for(const i of [0,9,18]){
    assert.deepEqual(ref.slice(i,i+6),["",0o666 & ~process.umask(),"EEXIST","value",0,0]);
    assert.equal(ref[i+6][0],"ERR_INVALID_ARG_VALUE");
  }
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
} finally {rmSync(dir,{recursive:true,force:true})}

