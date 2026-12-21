// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {build} from "esbuild";
import config from "./build.cjs";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-custom-promisifiers-"));
const app=join(dir,"app");
const probe=join(dir,"entry.cjs");

const handoff=String.raw`
  globalThis.__cavettoReceive=require("./standalone-entry.ts").onIdle;
  const pending=JSON.stringify({status:"OFFICIAL_BODY_DONE"});
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",pending],["insert",1,2,null]]));
`;
const script=String.raw`'use strict';
async function probeCustom(){
  const pairs=[];
  const fs = require("node:fs");
  const http2 = require("node:http2");
  const readline = require("node:readline");
  const stream = require("node:stream");
  const timers = require("node:timers");
  const child_process = require("node:child_process");
  const util = require("node:util");
  const promisify = util.promisify;
  const custom = util.promisify.custom;

  const candidates = [
    ["fs.exists", fs.exists],
    ["readline.Interface.prototype.question", readline.Interface.prototype.question],
    ["stream.finished", stream.finished],
    ["stream.pipeline", stream.pipeline],
    ["timers.setImmediate", timers.setImmediate],
    ["timers.setTimeout", timers.setTimeout],
    ["child_process.exec", child_process.exec],
    ["child_process.execFile", child_process.execFile],
    ["http2.connect", http2.connect],
  ];

  for (const entry of candidates) {
    const key = entry[0];
    const fn = entry[1];
    const pf = promisify(fn);
    pairs.push({ key: key, type: typeof pf, name: pf.name, isCustom: pf === fn[custom] });
  }

  const exists = promisify(fs.exists);
  pairs.push({ key: "fs.exists('.')", value: await exists(".") });
  pairs.push({ key: "fs.exists('absent-test-file.xyz')", value: await exists("absent-test-file.xyz") });

  let threwSync = false;
  let rejected = false;
  let code = null;
  try {
    const p = promisify(http2.connect)("ftp://localhost:9876");
    try {
      await p;
    } catch (err) {
      rejected = true;
      code = err.code;
    }
  } catch (err) {
    threwSync = true;
    code = err.code;
  }
  pairs.push({ key: "http2.connect ftp", threwSync: threwSync, rejected: rejected, code: code });


  return pairs;
}
function emit(pairs){
  const result=JSON.stringify({status:"PASS",payload:JSON.stringify(pairs)});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["text",2,result]]));
  else console.log("result="+result);
}
probeCustom().then(emit,err=>emit({error:String(err)}));`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}

try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  await build({...config.base,outfile:probe,plugins:[config.app],stdin:{resolveDir:import.meta.dirname,contents:handoff+script}});
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,app],dir);
  assert.equal(ref.length,12);
  assert.equal(ref[9].value,true);
  assert.equal(ref[10].value,false);
  assert.equal(ref[11].code,"ERR_HTTP2_UNSUPPORTED_PROTOCOL");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
