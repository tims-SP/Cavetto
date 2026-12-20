// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-runmain-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const m=process.getBuiltinModule('module'),fs=process.getBuiltinModule('fs'),path=process.getBuiltinModule('path');
const root=path.join(process.cwd(),"fixtures");
function save(name,text){const file=path.join(root,name);fs.mkdirSync(path.dirname(file),{recursive:true});fs.writeFileSync(file,text)}
function observe(run){try{return {ok:run()}}catch(e){return {name:e.name,code:e.code,message:String(e.message).split(root).join('<root>')}}}
save('data.json','{"v":1}');
const target=path.join(root,'data.json');
const state={};
const ret=m.runMain(target);
const entry=require.cache[target];
state.ret=ret;
state.main=require.main?require.main.filename:undefined;
state.mainModuleId=m._mainModule?m._mainModule.id:undefined;
state.cache=!!entry;
state.filename=entry?entry.filename:undefined;
state.loaded=entry?entry.loaded:undefined;
state.exports=entry?entry.exports:undefined;
state.parent=entry===undefined?'missing':entry.parent===null?'null':entry.parent===undefined?'undefined':entry.parent.id;
state.cacheKeys=Object.keys(require.cache).filter(k=>k.startsWith(root)).map(k=>k.slice(root.length));
state.mainLoaded=require.main?require.main.loaded:undefined;
state.resolved=require.resolve(target);
const firstExports=entry?entry.exports:undefined;
const ret2=m.runMain(target);
const entry2=require.cache[target];
state.second={ret:ret2,sameEntry:entry2===entry,sameExports:entry2?entry2.exports===firstExports:false,exports:entry2?entry2.exports:undefined};
state.missing=observe(()=>m.runMain(path.join(root,'missing.json')));
state.invalid=observe(()=>m.runMain(path.join(root,'invalid.json')));
save('invalid.json','{"broken":');
state.invalid=observe(()=>m.runMain(path.join(root,'invalid.json')));
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"fixtures")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",ret:ref.ret,loaded:ref.loaded,cache:ref.cache}));
}finally{rmSync(dir,{recursive:true,force:true})}
