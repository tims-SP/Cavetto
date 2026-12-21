// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {createRequire} from "node:module";
import {mkdtempSync,rmSync} from "node:fs";
import {join,resolve} from "node:path";
import {tmpdir} from "node:os";

const require=createRequire(import.meta.url);
const {build}=require("esbuild");
const config=require("./build.cjs");
const {loaderBuild}=require("./loader-build.cjs");

const exe=process.argv[2] ?? "";
if(!exe || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const here=import.meta.dirname;
const fixtureDir=join(here,"test/loader");
const main=join(fixtureDir,"main.cjs");

const dir=mkdtempSync(join(tmpdir(),"cavetto-register-interop-"));
const outfile=join(dir,"entry.js");

type Observation={status:string;registerReturnsUndefined:boolean[];syncFulfilled:boolean;identity:boolean;jsonValue:unknown;errors:string[];asyncFulfilled:boolean};

function parseResult(stdout:string,r:ReturnType<typeof spawnSync>,label:string):Observation {
  const output=stdout.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && output,`${label}: ${r.error?.message??(stdout+String(r.stderr)).slice(0,1250)}`);
  return JSON.parse(output) as Observation;
}

try {
  await assert.rejects(loaderBuild(["../outside.mjs"],fixtureDir),/normalized/);
  await assert.rejects(loaderBuild(["./a.mjs","./a.mjs"],fixtureDir),/Duplicate/);
  await assert.rejects(loaderBuild(["./missing.mjs"],fixtureDir),/not found/);
  const {workers,plugin}=await loaderBuild(["./a.mjs","./b.mjs","./fail.mjs"],fixtureDir);
  const banner={js:"// cavetto-workers "+JSON.stringify(workers).replaceAll("\u2028","\\u2028").replaceAll("\u2029","\\u2029")+"\nglobalThis.emit=value=>cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify(value)],['insert',1,2,null]]));"};
  await build({...config.base,entryPoints:[resolve(main)],plugins:[plugin,config.app],define:{__filename:JSON.stringify("/app/main.cjs")},banner,outfile});

  const reference=spawnSync(process.execPath,["-e",`globalThis.emit=value=>console.log("result="+JSON.stringify(value));require(${JSON.stringify(main)});`],{encoding:"utf8",timeout:10000,env:{...process.env,BENCH_DENY:"1"}});
  const referenceObservation=parseResult(reference.stdout??"",reference,"node");

  const actual=spawnSync(resolve(exe),[join(here,"dist/bootstrap.js"),outfile,join(dir,"state")],{encoding:"utf8",timeout:10000,env:{...process.env,BENCH_DENY:"1"}});
  const actualObservation=parseResult(actual.stdout??"",actual,"guest");

  assert.deepEqual(referenceObservation,{
    status:"PASS",registerReturnsUndefined:[true,true],syncFulfilled:false,identity:true,asyncFulfilled:true,
    jsonValue:{isMainThread:false,isInternalThread:true,loads:1,origin:"alpha",tag:"beta",type:"json"},
    builtin:true,namespaces:[true,true,true,false,false,false,false,true],errors:["ERR_FIXTURE","ERR_MODULE_NOT_FOUND","ERR_LOADER_CHAIN_INCOMPLETE","ERR_INVALID_RETURN_VALUE","ERR_LOADER_CHAIN_INCOMPLETE","ERR_FIXTURE","async-observed"]
  });
  assert.deepEqual(actualObservation,referenceObservation);
  assert.deepEqual(referenceObservation.status,"PASS");
  console.log(JSON.stringify(actualObservation));
} finally {
  rmSync(dir,{recursive:true,force:true});
}
