// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-format-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const util=process.getBuiltinModule('util');
const state={};
function observe(run){try{return {ok:run()}}catch(e){return {name:e.name,code:e.code,message:e.message}}}
class Custom{toString(){return 'custom!'}}
class Named{constructor(){this.a=1}}
const nullProto=Object.create(null);nullProto.x=1;
const sparse=[];sparse.length=3;sparse[1]='b';sparse.extra='e';
class Sparse extends Array{}
const sub=new Sparse();sub.length=3;sub[1]='b';sub.extra='e';
const alias=Object.create(null);alias.toString=function(){return 'alias!'};
state.strings=[util.format('%s',new Custom()),util.format('%s',new Named()),util.format('%s',nullProto),util.format('%s',{a:1}),util.format('%s',sparse),util.format('%s',sub),util.format('%s',alias)];
state.inspect=[util.inspect(new Custom()),util.inspect(new Named()),util.inspect(nullProto),util.inspect(sparse),util.inspect(sub)];
state.errors=[observe(()=>util.formatWithOptions(null,'%s',1)),observe(()=>util.formatWithOptions('x','%s',1)),observe(()=>util.formatWithOptions(undefined,'%s',1))];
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
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",steps:actual.strings.length,errors:actual.errors.length}));
}finally{rmSync(dir,{recursive:true,force:true})}