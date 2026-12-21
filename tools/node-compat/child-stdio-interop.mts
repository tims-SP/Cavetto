// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-child-stdio-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const writer = process.argv[2] === "writer";

if (writer) {
  const out = Buffer.from([0x00,0xff,0x80,0xc3,0x28,0x0a]);
  const err = Buffer.from([0xfe,0x00,0x0d,0x0a,0xe2,0x82,0xac,0x0a]);
  const text = "utf8-Ω-€-\u0000-end\n";
  process.stdout.write(out);
  process.stdout.write(text, "utf8");
  process.stderr.write(err);
  process.stderr.write(text, "utf8");
  console.error("console-error-line");
  setImmediate(()=>{
    if (typeof cavettoEmit==="function") {
      const complete=JSON.stringify({status:"PASS",writer:true});
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",complete],["insert",1,2,null]]));
    }
  });
} else {
  const {spawn}=process.getBuiltinModule("child_process");
  const target=typeof cavettoEmit==="function" ? "/app/entry.cjs" : __filename;
  const child=spawn(process.execPath,[target,"writer"]);
  const outChunks=[],errChunks=[],order=[];
  child.stdout.on("data",chunk=>outChunks.push(Buffer.from(chunk)));
  child.stderr.on("data",chunk=>errChunks.push(Buffer.from(chunk)));
  child.on("exit",()=>order.push("exit"));
  child.on("close",(code,signal)=>{
    order.push("close");
    const state={code,signal,order,stdout:Buffer.concat(outChunks).toString("hex"),stderr:Buffer.concat(errChunks).toString("hex")};
    const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
    if(typeof cavettoEmit==='function'){
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
    }else console.log("result="+answer);
  });
}`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_NODE_ENTRY_ARGV:JSON.stringify(["/app/entry.cjs","writer"]),BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(ref.order,["exit","close"]);
  assert.equal(ref.code,0);
  assert.equal(ref.signal,null);
  assert.ok(ref.stdout.startsWith("00ff80c3280a"));
  assert.ok(ref.stderr.startsWith("fe000d0a"));
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",stdout:ref.stdout.length/2,stderr:ref.stderr.length/2}));
}finally{rmSync(dir,{recursive:true,force:true})}
