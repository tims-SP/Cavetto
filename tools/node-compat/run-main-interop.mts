// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-runmain-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const m=process.getBuiltinModule('module'),fs=process.getBuiltinModule('fs'),path=process.getBuiltinModule('path');
const root=path.join(process.cwd(),"fixtures");
function save(name,text){const file=path.join(root,name);fs.mkdirSync(path.dirname(file),{recursive:true});fs.writeFileSync(file,text)}
function local(name){return typeof name==='string'&&!name.startsWith('.')?name.replace(root,'<root>'):name}
function observe(run){
  try {return {ok:run()===undefined}}
  catch(e){return {name:e.name,code:e.code,message:local(e.message),stack:e.requireStack}}
}
save('pkg/package.json','{"main":"lib/data.json"}');
save('pkg/lib/data.json','{"v":1}');
save('other.json','{"v":2}');
save('invalid.json','{"broken":');
const target=path.join(root,'pkg/lib/data.json');
const original=require.main;
const seen=[];
const hooks=m.registerHooks({
  resolve(id,ctx,next){
    seen.push(['resolve',local(id),ctx.parentURL,ctx.conditions]);
    return next(id);
  },
  load(url,ctx,next){
    seen.push(['load',local(url.slice('file://'.length)),ctx.format]);
    return next(url);
  },
});
function snapshot(){
  const main=process.mainModule;
  return {filename:local(main.filename),id:main.id,path:local(main.path),loaded:main.loaded,
    exports:main.exports,parentNull:main.parent===null,original:require.main===original,
    cached:require.cache[main.filename]===main};
}
const state={seen};
state.first=observe(()=>m.runMain(path.join(root,'pkg')));
state.initial=snapshot();
const entry=require.cache[target];
state.again=observe(()=>m.runMain(target));
state.same=process.mainModule===entry;
state.relative=observe(()=>m.runMain('./fixtures/other.json'));
state.second=snapshot();
state.old=observe(()=>m.runMain(path.join(root,'pkg')));
state.afterHit=snapshot();
state.missing=observe(()=>m.runMain(path.join(root,'missing.json')));
state.afterMissing=snapshot();
state.invalid=observe(()=>m.runMain(path.join(root,'invalid.json')));
state.afterInvalid=snapshot();
save('invalid.json','{"recovered":true}');
state.retry=observe(()=>m.runMain(path.join(root,'invalid.json')));
state.recovered=snapshot();
hooks.deregister();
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
  assert.equal(ref.initial.id,".");
  assert.equal(ref.initial.parentNull,true);
  assert.equal(ref.initial.original,true);
  assert.equal(ref.same,true);
  assert.deepEqual(ref.initial.exports,{v:1});
  assert.deepEqual(ref.second.exports,{v:2});
  assert.deepEqual(ref.afterHit,ref.second);
  assert.deepEqual(ref.afterMissing,ref.second);
  assert.equal(ref.missing.code,"MODULE_NOT_FOUND");
  assert.equal(ref.invalid.name,"SyntaxError");
  assert.equal(ref.afterInvalid.cached,false);
  assert.equal(ref.afterInvalid.loaded,false);
  assert.deepEqual(ref.recovered.exports,{recovered:true});
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"fixtures")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",hookEvents:ref.seen.length,cache:ref.same,recovered:ref.recovered.loaded}));
}finally{rmSync(dir,{recursive:true,force:true})}
