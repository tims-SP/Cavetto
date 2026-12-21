// Spec: docs/specs/node-compat.md
// Check readFile path validation and interop on the public API.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-path-"));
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
    const tests=["data",Buffer.from("data"),new Uint8Array(Buffer.from("data")),undefined,null,{},true,1.5,2**32,function named(){},Buffer.alloc(0),"",Buffer.from("a\0b"),"\0",new Uint8Array([97,0]),"\\u0000 \0"];
    fs.writeFileSync("data","hello");
    const error=(phase,e)=>[phase,e.name,e.code,e.code==="ENOENT"?"":e.message];
    for(const p of tests){
      let sync,promises;
      try{sync=fs.readFileSync(p,"utf8")}catch(e){sync=error("sync",e)}
      const callback=await new Promise(resolve=>{
        let returned=false;
        try{
          fs.readFile(p,"utf8",(e,data)=>resolve([returned,e?error("callback",e):data]));
          returned=true;
        }catch(e){resolve(error("throw",e))}
      });
      try{
        promises=await fs.promises.readFile(p,"utf8").then(data=>data,e=>error("reject",e));
      }catch(e){promises=error("throw",e)}
      trace.push([sync,callback,promises]);
    }
    try{fs.readFileSync(-1)}catch(e){trace.push(error("sync",e))}
    const controller=new AbortController();
    controller.abort();
    const options={signal:controller.signal};
    let returned=false;
    fs.readFile(null,options,e=>trace.push([returned,...error("abort",e)]));
    returned=true;
    try{await fs.promises.readFile(null,options)}catch(e){trace.push(error("reject",e))}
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
  assert.equal(ref.length,19);
  assert.deepEqual(ref[0],["hello",[true,"hello"],"hello"]);
  assert.equal(ref[3][1][0],"throw");
  assert.equal(ref[3][1][2],"ERR_INVALID_ARG_TYPE");
  assert.equal(ref[13][2][2],"ERR_INVALID_ARG_VALUE");
  assert.equal(ref[16][2],"ERR_OUT_OF_RANGE");
  assert.deepEqual(ref[17].slice(0,4),[false,"abort","AbortError","ABORT_ERR"]);
  assert.equal(ref[18][2],"ABORT_ERR");
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
} finally {rmSync(dir,{recursive:true,force:true})}

