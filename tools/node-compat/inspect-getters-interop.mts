// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-inspect-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const state={};
let seq=0;
const inspect=process.getBuiltinModule('util').inspect;
const mark=tag=>state.log.push({seq:seq++,tag});
state.log=[];
state.cases=[];
const capture=f=>{try{return f();}catch(e){return 'THROW '+String(e);}};
const add=(name,fn)=>state.cases.push({name,value:capture(fn)});
class Own{constructor(){this._v=7;mark('ctor');}get val(){mark('get val');return this._v;}set val(x){mark('set val');this._v=x;}}
class Hidden{get h(){mark('get h');return this._hid===undefined?42:this._hid;}set h(x){this._hid=x;}}
class HiddenOwn extends Hidden{constructor(){super();this.own=1;}}
class Proto{get p(){mark('get p');return this.tag;}}
class Shadow extends Proto{constructor(){super();this.tag='shadow';Object.defineProperty(this,'p',{value:'own',enumerable:true});}}
class Throws{get bad(){mark('get bad');throw 'boom';}}
const own=new Own();
add('own getters true',()=>inspect(own,{getters:true}));
add('own getters get',()=>inspect(own,{getters:'get'}));
add('own getters set',()=>inspect(own,{getters:'set'}));
add('own getters false',()=>inspect(own,{getters:false}));
add('own getters default',()=>inspect(own));
add('own getters true hidden',()=>inspect(own,{getters:true,showHidden:true}));
const hid=new HiddenOwn();
add('hidden inherited true',()=>inspect(hid,{getters:true,showHidden:true}));
add('hidden inherited false',()=>inspect(hid,{getters:false,showHidden:true}));
const sh=new Shadow();
add('shadow prototype',()=>inspect(sh,{getters:true}));
add('shadow showHidden',()=>inspect(sh,{getters:true,showHidden:true}));
add('throws string',()=>inspect(new Throws(),{getters:true,showHidden:true}));
const circ={};circ.self=circ;Object.defineProperty(circ,'g',{get(){mark('get circ');return circ;},enumerable:true});
add('circular getters',()=>inspect(circ,{getters:true,depth:1}));
add('depth0',()=>inspect({a:{b:{c:1}}},{depth:0}));
add('depth1',()=>inspect({a:{b:{c:1}}},{depth:1,getters:true}));
const rec={x:1};Object.defineProperty(rec,'r',{get(){mark('get rec');return this===rec?'SELF':'OTHER';},enumerable:true});
add('receiver',()=>inspect(rec,{getters:true}));
const before=state.log.length;
inspect(rec,{getters:false});
state.disabledCalls=state.log.length-before;
for(const getters of [true,false,"get","set"]){
  const o={get g(){mark("get g");return 1;},get s(){mark("get s");return 2;},set s(v){mark("set s");}};
  add("selection "+getters,()=>inspect(o,{getters}));
}
state.finalLog=state.log.map(e=>e.tag);
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(actual,ref);
  assert.equal(actual.disabledCalls,0);
  assert.equal(actual.finalLog.includes("set s"),false);
  console.log(JSON.stringify({status:"PASS",cases:actual.cases.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
