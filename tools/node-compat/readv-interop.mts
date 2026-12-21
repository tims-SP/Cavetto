// Spec: docs/specs/node-compat.md
// Check readv interop on the public API.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-readv-"));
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
    const err=(phase,e)=>[phase,e.name,e.code,e.message];
    const path="readv-data";
    const content=Buffer.from("abcdefghij");
    fs.writeFileSync(path,content);

    const fd=fs.openSync(path,"r");
    const okBuf=Buffer.alloc(4);
    const badReturn=await new Promise(resolve=>{
      let returned=false;
      try{
        fs.readv(fd,new Uint8Array(2),0,e=>resolve([returned,e?err("callback",e):"ok"]));
        returned=true;
      }catch(e){resolve(err("throw",e))}
    });
    trace.push(["readv-invalid-array",badReturn]);

    const badFdReturn=await new Promise(resolve=>{
      let returned=false;
      try{
        fs.readv(-1,[okBuf],0,e=>resolve([returned,e?err("callback",e):"ok"]));
        returned=true;
      }catch(e){resolve(err("throw",e))}
    });
    trace.push(["readv-invalid-fd",badFdReturn]);

    const a=Buffer.alloc(3);
    const b=Buffer.alloc(4);
    const c=Buffer.alloc(3);
    const views=[a,b,c];
    const syncRead=fs.readvSync(fd,views,0);
    trace.push(["readvSync",syncRead,[a.toString(),b.toString(),c.toString()]]);

    const a2=Buffer.alloc(3);
    const b2=Buffer.alloc(4);
    const c2=Buffer.alloc(3);
    const views2=[a2,b2,c2];
    const handle=await fs.promises.open(path,"r");
    const promisedRead=await handle.readv(views2,0);
    trace.push(["promises-readv",promisedRead.bytesRead,promisedRead.buffers===views2,[a2.toString(),b2.toString(),c2.toString()]]);

    const a3=Buffer.alloc(3);
    const b3=Buffer.alloc(4);
    const c3=Buffer.alloc(3);
    const views3=[a3,b3,c3];
    const cbReturn=await new Promise(resolve=>{
      let returned=false;
      fs.readv(fd,views3,0,(e,n,out)=>{
        resolve([returned,e?err("callback",e):"ok",n,out===views3,[a3.toString(),b3.toString(),c3.toString()]]);
      });
      returned=true;
    });
    trace.push(["readv-callback-async-and-identity",cbReturn]);

    const a4=Buffer.alloc(3);
    const b4=Buffer.alloc(4);
    const c4=Buffer.alloc(3);
    const views4=[a4,b4,c4];
    const nonNumeric=await new Promise(resolve=>{
      fs.readv(fd,views4,"0",(e,n)=>{
        resolve([e?err("callback",e):"ok",n,[a4.toString(),b4.toString(),c4.toString()]]);
      });
    });
    trace.push(["readv-nonnumeric-position",nonNumeric]);

    try{fs.readv(fd,views,0,1)}catch(e){trace.push(err("throw",e))}
    try{fs.readvSync(fd,[Buffer.alloc(1),null])}catch(e){trace.push(err("throw",e))}
    await handle.close();
    fs.closeSync(fd);
    const closedBuf=Buffer.alloc(3);
    const closedViews=[closedBuf];
    const closedError=await new Promise(resolve=>{
      fs.readv(fd,closedViews,0,(e,n,out)=>{
        resolve([e?.code,n,out===closedViews,closedBuf.toString()]);
      });
    });
    trace.push(["readv-closed-fd",closedError]);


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
  assert.equal(ref.length,9);
  assert.equal(ref[0][1][2],"ERR_INVALID_ARG_TYPE");
  assert.equal(ref[1][1][2],"ERR_OUT_OF_RANGE");
  assert.deepEqual(ref[4][1],[true,"ok",10,true,["abc","defg","hij"]]);
  assert.deepEqual(ref[8][1].slice(0,3),["EBADF",0,true]);
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
} finally {rmSync(dir,{recursive:true,force:true})}

