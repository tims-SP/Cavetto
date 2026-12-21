// Spec: docs/specs/node-compat.md
// Check readFile behavior on directories across sync, callback and promise APIs.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-readfile-dir-"));
const probe=join(dir,"descriptor.cjs");
const script=String.raw`{
  const fs=process.getBuiltinModule("fs");
  const path=process.getBuiltinModule("path");
  const report=payload=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
    if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  const info=e=>e?{name:e.name,code:e.code,errno:e.errno,message:e.message,syscall:e.syscall,path:e.path??null}:null;
  async function compare(){
    const trace=[];
    const base="diag-reads";
    const file=path.join(base,"short");
    fs.mkdirSync(base,{recursive:true});
    fs.writeFileSync(file,"abcdef");

    const dirOptions=[undefined,{buffer:Buffer.alloc(8)},{flag:"r+"},"utf8"];

    for (const options of dirOptions) {
      try {
        fs.readFileSync(base,options);
        trace.push(["sync",options??null,"accepted"]);
      } catch (e) {
        trace.push(["sync",options??null,info(e)]);
      }
    }

    for (const options of dirOptions) {
      let sync=true;
      const pending=new Promise(resolve=>{
        const result=fs.readFile(base,options,(err,data)=>{
          resolve(["callback",options??null,sync,info(err),err?null:data.toString()]);
        });
        trace.push(["callback-return",options??null,result===undefined]);
        sync=false;
      });
      trace.push(await pending);
    }

    for (const options of dirOptions) {
      try {
        await fs.promises.readFile(base,options);
        trace.push(["promise",options??null,"accepted"]);
      } catch (e) {
        trace.push(["promise",options??null,info(e)]);
      }
    }

    const fd=fs.openSync(file,"r");
    trace.push(["fd-buf-first",fs.readFileSync(fd).toString()]);
    const empty=fs.readFileSync(fd);
    trace.push(["fd-buf-eof",empty.toString(),empty.length]);
    try {
      trace.push(["fd-buf-eof-read",fs.readFileSync(fd).toString()]);
    } catch (e) {
      trace.push(["fd-buf-eof-read-error",info(e)]);
    }
    fs.closeSync(fd);

    const fd2=fs.openSync(file,"r");
    trace.push(["fd-utf8-first",fs.readFileSync(fd2,{encoding:"utf8"})]);
    trace.push(["fd-utf8-eof",fs.readFileSync(fd2,{encoding:"utf8"})]);
    fs.closeSync(fd2);

    const h=await fs.promises.open(file,"r");
    trace.push(["fh-buf-first",(await h.readFile()).toString()]);
    trace.push(["fh-buf-eof",(await h.readFile()).toString()]);
    await h.close();

    const h2=await fs.promises.open(file,"r");
    trace.push(["fh-utf8-first",await h2.readFile({encoding:"utf8"})]);
    trace.push(["fh-utf8-eof",await h2.readFile({encoding:"utf8"})]);
    await h2.close();

    const sizes=[];
    const opts={buffer(size){sizes.push(size);return Buffer.alloc(8)}};

      try{fs.readFileSync(base,opts);trace.push(["dir-sync-opts","accepted"]);}catch(e){trace.push(["dir-sync-opts",info(e)]);}
      const dfd=fs.openSync(base,"r");
      try{
        try{fs.readFileSync(dfd);trace.push(["dir-fd-sync","accepted"]);}catch(e){trace.push(["dir-fd-sync",info(e)]);}
        try{fs.readFileSync(dfd,opts);trace.push(["dir-fd-sync-opts","accepted"]);}catch(e){trace.push(["dir-fd-sync-opts",info(e)]);}
        try{await fs.promises.readFile(base,opts);trace.push(["dir-promise-opts","accepted"]);}catch(e){trace.push(["dir-promise-opts",info(e)]);}
      }finally{fs.closeSync(dfd);}
      const dh=await fs.promises.open(base,"r");
      try{
        try{await dh.readFile();trace.push(["dir-fh","accepted"]);}catch(e){trace.push(["dir-fh",info(e)]);}
        try{await dh.readFile(opts);trace.push(["dir-fh-opts","accepted"]);}catch(e){trace.push(["dir-fh-opts",info(e)]);}
      }finally{await dh.close();}
    trace.push(["sizes",sizes]);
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
  assert.equal(ref.length,32);
  for(const [,error] of ref.slice(25,31)) {
    assert.equal(error.code,"EISDIR");
    assert.equal(error.syscall,"read");
    assert.equal(error.errno,-21);
  }
  assert.deepEqual(ref[31],["sizes",[0,0,0,0]]);
  for(let i=0;i<4;i++){
    assert.equal(ref[4+i*2][2],true);
    assert.equal(ref[5+i*2][2],false);
    for(const e of [ref[i][2],ref[5+i*2][3],ref[12+i][2]]) {
      assert.equal(e.code,"EISDIR");
      assert.equal(e.syscall,i===2?"open":"read");
      assert.equal(e.errno,-21);
    }
  }
  assert.deepEqual(ref.slice(16,25),[
    ["fd-buf-first","abcdef"],
    ["fd-buf-eof","",0],
    ["fd-buf-eof-read",""],
    ["fd-utf8-first","abcdef"],
    ["fd-utf8-eof",""],
    ["fh-buf-first","abcdef"],
    ["fh-buf-eof",""],
    ["fh-utf8-first","abcdef"],
    ["fh-utf8-eof",""],
  ]);
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
} finally {rmSync(dir,{recursive:true,force:true})}
