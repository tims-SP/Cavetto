// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import config from "./build.cjs";

const arg = process.argv[2];
if (!arg) throw Error("Expected node_async executable");
const exe = resolve(arg);
const first = String.raw`globalThis.events.push([module.id,require.main===module,process.mainModule===module,module.loaded,require.cache[module.filename]===module]);`;
const second = String.raw`globalThis.events.push("esm");`;
const launch = String.raw`globalThis.events=[];
const m=process.getBuiltinModule('module');
m.runMain(process.cwd()+'/first.cjs');
m.runMain(process.cwd()+'/first.cjs');
m.runMain(process.cwd()+'/second.mjs');
m.runMain(process.cwd()+'/second.mjs');
globalThis.events.push("sync");
setImmediate(()=>{
  const json=JSON.stringify({status:"PASS",payload:JSON.stringify(globalThis.events)});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
  else console.log("result="+json);
});`;
const dir=mkdtempSync(join(tmpdir(),"cavetto-main-script-"));
function run(cmd:string,args:string[]) {
  const r=spawnSync(cmd,args,{cwd:dir,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1600));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS");
  return JSON.parse(outer.payload);
}
try{
  writeFileSync(join(dir,"first.cjs"),first);
  writeFileSync(join(dir,"second.mjs"),second);
  writeFileSync(join(dir,"launch.cjs"),launch);
  const ref=run(process.execPath,[join(dir,"launch.cjs")]);
  const expected=JSON.parse(JSON.stringify([[".",true,true,false,true],"sync","esm"]));
  assert.deepEqual(ref,expected);
  const original=process.cwd();
  let banner;
  process.chdir(dir);
  try{banner=await config.mainBanner(["./first.cjs","./second.mjs"]);}finally{process.chdir(original);}
  writeFileSync(join(dir,"guest.cjs"),banner+"\n"+launch);
  const actual=run(exe,[join(import.meta.dirname,"dist/bootstrap.js"),join(dir,"guest.cjs"),join(dir,"app")]);
  assert.deepEqual(actual,expected);
  console.log(JSON.stringify({status:"PASS"}));
}finally{rmSync(dir,{recursive:true,force:true});}
