// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-stream-eof-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
function emit(state){
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
}

async function run(){
  const pairs = [];
  const { Readable } = require("stream");

  for (const later of [false, true]) {
    const events = [];
    const r = new Readable({ read() {} });
    r.push(null);
    if (later) await new Promise(resolve => setImmediate(resolve));
    r.on("readable", () => { events.push("readable"); r.read(); });
    await new Promise(resolve => r.once("end", resolve));
    events.push("end");
    pairs.push({label: later ? "late listener" : "immediate listener", events});
  }

  {
    const r = new Readable({ read() {} });
    r.push(Buffer.from([0x61, 0xf0, 0x9f]));
    r.push(null);
    r.setEncoding("utf8");
    const result = { readableLength: r.readableLength, read: r.read() };
    pairs.push({ label: "utf8 incomplete multibyte", result: result });
  }

  {
    const r = new Readable({ read() {} });
    r.push(Buffer.from([0x61, 0xf0, 0x9f]));
    r.push(Buffer.from([0x8e, 0x89]));
    r.push(null);
    r.setEncoding("utf8");
    const result = { readableLength: r.readableLength, read: r.read() };
    pairs.push({ label: "utf8 complete multibyte", result: result });
  }

  emit({pairs});
}
run().catch(err=>emit({error:String(err)}));`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}

try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.ok(!ref.error && !actual.error, JSON.stringify([ref.error,actual.error]));
  assert.equal(ref.pairs.length,4);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:4}));
}finally{rmSync(dir,{recursive:true,force:true})}
