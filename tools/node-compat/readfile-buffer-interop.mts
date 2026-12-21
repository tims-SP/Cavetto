// Spec: docs/specs/node-compat.md
// Check readFile destination buffers and factories on the public API.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-readfile-"));
const probe=join(dir,"descriptor.cjs");
const script=String.raw`{
  const fs=process.getBuiltinModule("fs");
  const report=payload=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
    if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  async function compare(){
    const trace=[];
    fs.writeFileSync("view","abcdef");
    const callback=(options)=>new Promise((resolve,reject)=>fs.readFile("view",options,(err,d)=>err?reject(err):resolve(d)));
    for (const read of [o=>fs.readFileSync("view",o),callback,o=>fs.promises.readFile("view",o)]) {
      const a=new Uint8Array(12).fill(120),buffer=a.subarray(2,10);
      const b=await read({buffer});
      trace.push([b.toString(),b.buffer===a.buffer,b.byteOffset,Array.from(a)]);
      let size;
      const text=await read({buffer(n){size=n;return Buffer.alloc(n+1)},encoding:"utf8"});
      trace.push([text,size]);
      for (const bad of [null,Buffer.alloc(5),()=>Buffer.alloc(1),()=>null]) {
        try {
          await read({buffer:bad});
          trace.push("accepted");
        } catch (e) {
          trace.push([e.name,e.code,e.message]);
        }
      }
    }
    const h=await fs.promises.open("view","r");
    try {
      await h.read(Buffer.alloc(2));
      let n;
      const b=await h.readFile({buffer(size){n=size;return Buffer.alloc(size)}});
      trace.push([n,b.toString()]);
    } finally {
      await h.close();
    }
    const fd=fs.openSync("view","r");
    try {
      const view=new DataView(new ArrayBuffer(12),3,7);
      const fail=()=>{throw Error("factory failed")};
      try {fs.readFileSync(fd,{buffer:fail});} catch(e){trace.push(e.message);}
      const data=fs.readFileSync(fd,{buffer:view});
      trace.push([data.toString(),data.buffer===view.buffer,data.byteOffset,fs.fstatSync(fd).size]);
    } finally {fs.closeSync(fd);}
    let inline=true;
    try {fs.readFile("view",{buffer:null},()=>{throw Error("unexpected callback")});}
    catch(e){trace.push([inline,e.code]);}
    const tooSmall=new Promise(resolve=>fs.readFile("view",{buffer:Buffer.alloc(2)},e=>resolve([inline,e.code])));
    inline=false;
    trace.push(await tooSmall);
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
  assert.equal(ref.length,23);
  for(const i of [0,6,12]){
    assert.deepEqual(ref[i],["abcdef",true,2,[120,120,97,98,99,100,101,102,120,120,120,120]]);
    assert.deepEqual(ref[i+1],["abcdef",6]);
    assert.deepEqual(ref.slice(i+2,i+6).map((e:string[])=>e[1]),["ERR_INVALID_ARG_TYPE","ERR_INVALID_ARG_VALUE","ERR_INVALID_ARG_VALUE","ERR_INVALID_ARG_TYPE"]);
  }
  assert.deepEqual(ref[18],[6,"cdef"]);
  assert.deepEqual(ref.slice(19),["factory failed",["abcdef",true,3,6],[true,"ERR_INVALID_ARG_TYPE"],[false,"ERR_INVALID_ARG_VALUE"]]);
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
} finally {rmSync(dir,{recursive:true,force:true})}
