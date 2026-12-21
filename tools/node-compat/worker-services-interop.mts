// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync} from "node:fs";
import {join,resolve} from "node:path";
import {tmpdir} from "node:os";
import {build} from "esbuild";
import config from "./build.cjs";

const exe=process.argv[2] ?? "";
if(!exe || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const here=import.meta.dirname;

const dir=mkdtempSync(join(tmpdir(),"cavetto-workers-"));
const outfile=join(dir,"entry.js");
const define={__filename:JSON.stringify("/entry.cjs")};
function run(cmd:string,args:string[],listen=false,entry=false,files=false) {
  const r=spawnSync(cmd,args,{encoding:"utf8",timeout:10000,cwd:files?dir:undefined,env:{...process.env,
    BENCH_APP_FILES:files?"1":"0",
    BENCH_NODE_ENTRY_ARGV:entry?JSON.stringify(["/entry.cjs","child"]):undefined,
    BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:listen?"1":"0"}});
  const output=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && output,r.error?.message??(r.stdout+r.stderr).slice(0,1250));
  return JSON.parse(output) as {status:string};
}
async function compare(name:string,listen=false) {
  const source=join(here,name);
  const text=readFileSync(source,"utf8");
  const entries=await config.literalWorkerEntries(source,text);
  if(name==="worker-inline-fixture.cjs")assert.equal(Object.keys(entries).length,4);
  else if(name==="worker-sqlite-fixture.cjs")assert.equal(Object.keys(entries).length,1);
  else entries["/entry.cjs"]=await config.workerSource(source,{define});
  const banner={js:"// cavetto-workers "+JSON.stringify(entries).replaceAll("\u2028","\\u2028").replaceAll("\u2029","\\u2029")};
  await build({...config.base,entryPoints:[source],outfile,define,banner,plugins:[config.app]});
  const files=name.startsWith("worker-file-");
  const reference=run(process.execPath,[source],false,false,files);
  const actual=run(resolve(exe),[join(here,"dist/bootstrap.js"),outfile,dir],listen,name==="worker-child-fixture.cjs",files);
  assert.equal(reference.status,"PASS");
  if (name === "worker-inline-fixture.cjs") {
    assert.deepEqual(reference, {status: "PASS", shared: "initial", rows: [
      {code: 0, messages: [true, 0, "drained"]},
      {code: 17, messages: [17]},
      {code: 23, messages: [23]},
      {code: 19, messages: [0]},
    ]});
  }
  assert.deepEqual(actual,reference);
  console.log(JSON.stringify(actual));
}
try {
  assert.deepEqual(Object.keys(await config.literalWorkerEntries("dynamic.cjs",
    "new Worker(source,{eval:true});new Worker(`prefix ${code}`,{eval:true})")),[]);
  await compare("worker-inline-fixture.cjs");
  await compare("worker-sqlite-fixture.cjs");
  await compare("worker-services-fixture.cjs");
  await compare("worker-net-fixture.cjs",true);
  await compare("worker-file-fixture.cjs");
  await compare("worker-file-return-fixture.cjs");
  await compare("worker-env-fixture.cjs");
  await compare("worker-finalization-fixture.cjs");
  if(process.platform==="linux") await compare("worker-child-fixture.cjs");
} finally {rmSync(dir,{recursive:true,force:true});}
