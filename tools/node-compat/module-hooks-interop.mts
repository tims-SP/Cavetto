// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-hooks-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const m=process.getBuiltinModule('module'), req=m.createRequire('/app/lib/entry.cjs');
const state={};
function observe(run){try{return {ok:run()}}catch(e){return {name:e.name,code:e.code,message:e.message}}}
function active(hooks,run){const h=m.registerHooks(hooks);try{return run(h)}finally{h.deregister()}}
const trace=[];
function entry(tag){
 return {
  resolve(spec,ctx,next){
   trace.push([tag,'resolve',spec,ctx.parentURL,Array.from(ctx.conditions),Object.getPrototypeOf(ctx)===null,Object.keys(ctx)]);
   const out=next(spec==='redirect'?'node:url':spec,ctx);
   trace.push([tag,'resolved',out,Object.keys(out),Object.getPrototypeOf(out)===null]);return out
  },
  load(url,ctx,next){
   trace.push([tag,'load',url,ctx.format,Array.from(ctx.conditions),Object.getPrototypeOf(ctx)===null,Object.keys(ctx)]);
   const out=next(url,ctx);trace.push([tag,'loaded',out,Object.keys(out),Object.getPrototypeOf(out)===null]);return out
  }
 }
}
const one=m.registerHooks(entry(1)), two=m.registerHooks(entry(2));
state.shape=[one.constructor.name,Object.keys(one),Object.isFrozen(one),typeof one.deregister,Object.getOwnPropertySymbols(one).length,one.deregister.length,m.registerHooks.length];
state.alias=req('redirect')===process.getBuiltinModule('url');
state.resolve=req.resolve('redirect');
one.deregister();one.deregister();
state.explicit=req.resolve('node:path');
state.identity=req('path')===process.getBuiltinModule('path');
two.deregister();
state.trace=trace;
state.released=observe(()=>req('redirect'));
state.requestErrors=['node:unknown',3,''].flatMap(id=>[observe(()=>req(id)),observe(()=>req.resolve(id))]);
state.descriptors=[m.registerHooks.name,m.prototype.load.name,m.prototype.load.length,
  Object.getOwnPropertyDescriptor(m.prototype,'load').enumerable];
const merge=[];
active({resolve(k,c,n){merge.push([k,c.parentURL,c.conditions]);return n(k,c)}},()=>{
  active({resolve(k,c,n){
    const out=n('path',{parentURL:'file:///app/elsewhere.js',conditions:['custom']});
    merge.push([c.parentURL,c.conditions]);return {...out,shortCircuit:false};
  }},()=>req.resolve('merged'));
});
state.merge=merge;
state.failure=observe(()=>active({resolve(){throw new Error('hook error')}},()=>req('node:url')));
state.recovered=req('node:url')===process.getBuiltinModule('url');
state.errors=[{resolve:'bad'},{load:true},{resolve(){return{url:'node:path'}}},{load(){return{source:null}}},{resolve(){return {shortCircuit:true,url:1}}},{resolve(){return{shortCircuit:true}}}].map(h=>observe(()=>active(h,()=>req('node:url')!==undefined)));
for(const mode of ['string','bytes','noFlag','bad']){
 const alias='fixture-'+mode;
 const calls=[];
 state[mode]=observe(()=>active({
  resolve(spec,ctx,next){calls.push('resolve');return spec===alias?{url:'mem:///'+alias,format:'json',shortCircuit:true}:next(spec,ctx)},
  load(url,ctx,next){calls.push('load');const json='{"a":2}';return {format:'json',shortCircuit:mode!=='noFlag',source:mode==='string'||mode==='noFlag'?json:mode==='bytes'?Buffer.from(json):42}}
 },()=>{const a=req(alias),b=req(alias);return [a,a===b,calls]}));
}

const fs=process.getBuiltinModule('fs'),path=process.getBuiltinModule('path');
const root=process.cwd();
const lib=path.join(root,'files');
const json=path.join(lib,'data #1.json');
const relative='./data #1.json';
const read=m.createRequire(path.join(lib,'main.cjs'));
fs.mkdirSync(lib,{recursive:true});
fs.writeFileSync(json,'\uFEFF{"count":7}');
const parent=new m('parent'),child=new m('child',parent);
const value=child.load(json);
state.direct=[value,child.id,child.path,child.filename===json,child.loaded,child.paths[0]===path.join(lib,'node_modules'),
  child.exports,parent.children[0]===child,!!read.cache[json],observe(()=>child.load(json)).code];
const a=read(relative),b=read(relative);
state.data=[a,a===b,read.resolve(relative)===json,read.cache[json].exports===a,read.cache[json].loaded,read.cache[json].filename===json];
delete read.cache[json];
fs.writeFileSync(json,'{');
state.syntax=[observe(()=>read(relative)).name,!!read.cache[json]];
fs.writeFileSync(json,'{"count":8}');
state.retry=[read(relative),read(relative)===a,read('./data #1')===read(relative)];
const blocked=path.join(lib,'pending.json');
state.missing=[observe(()=>read('./pending.json')).code,!!read.cache[blocked]];
const intercept=[];
active({load(u,c,n){const data=n(u,c);intercept.push([u.endsWith('/pending.json'),c.format,typeof data.source]);return {...data,source:'{"replaced":true}',shortCircuit:false}}},
 ()=>{fs.writeFileSync(blocked,'{}');state.modified=read('./pending.json')});
state.intercept=intercept;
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
  console.log(JSON.stringify({status:"PASS",steps:actual.trace.length,invalid:actual.errors.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
