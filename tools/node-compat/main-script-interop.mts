// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdirSync,mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import config from "./build.cjs";

const arg = process.argv[2];
if (!arg || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const exe = resolve(arg);
const first = String.raw`const path=require("node:path");
globalThis.events.push([module.id,require.main===module,process.mainModule===module,module.loaded,
  require.cache[module.filename]===module,path.basename(__filename),path.dirname(__filename)===__dirname]);
module.exports={value:42};`;
const second = String.raw`import {basename} from "node:path";
globalThis.events.push(["esm",basename(process.mainModule.filename)]);`;
const launch = String.raw`globalThis.events=[];
const m=process.getBuiltinModule('module');
const fs=process.getBuiltinModule('fs'),path=process.getBuiltinModule('path');
for(const [name,file] of [['cjs','first.cjs'],['esm','second.mjs']]){
  const pkg=path.join(process.cwd(),name);
  fs.mkdirSync(pkg,{recursive:true});
  fs.writeFileSync(path.join(pkg,'package.json'),JSON.stringify({main:file}));
  m.runMain(pkg);
  m.runMain(path.join(pkg,file));
}
globalThis.events.push(["sync",process.mainModule.exports.value]);
Promise.resolve().then(()=>globalThis.events.push("promise"));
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
  mkdirSync(join(dir,"cjs"));
  mkdirSync(join(dir,"esm"));
  writeFileSync(join(dir,"cjs","first.cjs"),first);
  writeFileSync(join(dir,"esm","second.mjs"),second);
  writeFileSync(join(dir,"launch.cjs"),launch);
  const ref=run(process.execPath,[join(dir,"launch.cjs")]);
  const expected=[[".",true,true,false,true,"first.cjs",true],["sync",42],"promise",["esm","first.cjs"]];
  assert.deepEqual(ref,expected);
  const original=process.cwd();
  let banner;
  process.chdir(dir);
  try{banner=await config.mainBanner(["./cjs/first.cjs","./esm/second.mjs"]);}finally{process.chdir(original);}
  writeFileSync(join(dir,"guest.cjs"),banner+"\n"+launch);
  const actual=run(exe,[join(import.meta.dirname,"dist/bootstrap.js"),join(dir,"guest.cjs"),join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",events:actual}));
}finally{rmSync(dir,{recursive:true,force:true});}
