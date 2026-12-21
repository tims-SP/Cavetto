// Spec: docs/specs/node-compat.md
// Compare recursive Dir traversal and raw Unix names without host path access.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-dir-"));
const probe=join(dir,"dir.cjs");
const script=String.raw`{
  const fs=process.getBuiltinModule("fs");
  const report=payload=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
    if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const render=d=>[d.parentPath,String(d.name),d.isDirectory(),d.isFile(),d.isSymbolicLink(),Buffer.isBuffer(d.name)];
  async function compare(){
    fs.mkdirSync("tree/sub/nested",{recursive:true});
    for(const f of ["root","sub/a","sub/b","sub/nested/z"])fs.writeFileSync("tree/"+f,"x");
    fs.symlinkSync("sub","tree/link");
    const rows=[];
    for(const bufferSize of [1,2,32])for(const encoding of ["buffer","utf8"]){
      const opts={recursive:encoding==="utf8",encoding,bufferSize};
      const d=fs.opendirSync("tree",opts);
      const sync=[];
      for(let e;(e=d.readSync());)sync.push(render(e));
      d.closeSync();
      const async=[];
      for await(const e of await fs.promises.opendir("tree",opts))async.push(render(e));
      // File systems can enumerate siblings in different orders.
      rows.push([sync.sort(),async.sort()]);
    }
    const d=fs.opendirSync("tree");
    d.processReadResult("virtual",["x",1,"subdir",2,"link",3,"sock",5]);
    const injected=Array.from({length:4},()=>render(d.readSync()));
    d.closeSync();
    fs.mkdirSync("bytes");
    const path=Buffer.concat([Buffer.from("bytes/"),Buffer.from([0xfe,0x80,0x33])]);
    fs.writeFileSync(path,"first");
    const handle=await fs.promises.open(path,"r");
    const read=await handle.readFile("utf8");
    await handle.close();
    const raw=fs.readdirSync("bytes",{encoding:"buffer"})[0].toString("hex");
    const entries=await fs.promises.readdir("bytes",{encoding:"buffer",withFileTypes:true});
    const files=entries.map(e=>e.name.toString("hex"));
    fs.unlinkSync(path);
    if(typeof cavettoEmit==="function"){
      // The byte path must go through the same component checks as text.
      for(const part of ["../","x:/","a\\"]){
        const bad=Buffer.concat([Buffer.from(part),Buffer.from([0xff])]);
        for(const read of [()=>fs.statSync(bad),()=>fs.openSync(bad,"r")]){
          let code;
          try{read()}catch(e){code=e.code}
          if(code!=="EACCES")throw Error("invalid byte path accepted: "+code);
        }
      }
    }
    const invalid=fs.opendirSync("tree",{encoding:"buffer",recursive:true});
    let error;
    try{while(invalid.readSync()){} }catch(e){error=e.code}finally{invalid.closeSync()}
    return {error,rows,injected,read,raw,files,remaining:fs.readdirSync("bytes")};
  }
  compare().then(report,e=>report(String(e)));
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
  assert.equal(ref.rows?.length,6,JSON.stringify(ref));
  for(const [sync,async] of ref.rows){
    assert.equal(sync.length,sync[0][5]?3:7);
    assert.deepEqual(sync,async);
  }
  assert.equal(ref.error,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.raw,"fe8033");
  assert.equal(ref.read,"first");
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",rows:ref.rows.length,raw:ref.raw}));
} finally {rmSync(dir,{recursive:true,force:true})}
