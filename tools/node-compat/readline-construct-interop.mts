// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-construct-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {PassThrough}=process.getBuiltinModule('stream');
const readline=process.getBuiltinModule('readline');
const readlinePromises=process.getBuiltinModule('readline/promises');
function attempt(fn){
  try{return {ok:true,value:fn()};}
  catch(error){return {ok:false,name:error.name,code:error.code,message:error.message};}
}
function make(inputTTY,outputTTY){
  const input=new PassThrough();
  const output=new PassThrough();
  output.resume();
  if(inputTTY!==undefined) input.isTTY=inputTTY;
  if(outputTTY!==undefined) output.isTTY=outputTTY;
  return {input,output};
}
function describe(rl,Interface){
  return {
    ctorName:rl.constructor&&rl.constructor.name,
    instanceOfInterface:rl instanceof Interface,
    constructorMatches:rl.constructor===Interface,
    protoIsInterfaceProto:Object.getPrototypeOf(rl)===Interface.prototype,
    terminal:rl.terminal,
    hasTerminal:Object.hasOwn(rl,'terminal'),
    question:typeof rl.question,
    hasCompleter:Object.hasOwn(rl,'completer'),
  };
}
const state={};
for(const [kind,mod,legacy] of [
  ['readline',readline,true],
  ['promises',readlinePromises,false],
]){
  const Interface=mod.Interface;
  const factory=mod.createInterface;
  state[kind+'.new']=attempt(()=>{
    const {input,output}=make(true,true);
    const rl=new Interface({input,output});
    const info=describe(rl,Interface);
    rl.close();
    return info;
  });
  state[kind+'.factory']=attempt(()=>{
    const {input,output}=make(true,true);
    const rl=factory({input,output});
    const info=describe(rl,Interface);
    rl.close();
    return info;
  });
  if(legacy){
    state[kind+'.call']=attempt(()=>{
      const {input,output}=make(true,true);
      const rl=Interface({input,output});
      const info=describe(rl,Interface);
      rl.close();
      return info;
    });
  }
  state[kind+'.factory.name']=factory.name;
  state[kind+'.factory.type']=typeof factory;
  state[kind+'.proto.has']=Object.getOwnPropertyNames(factory.prototype).sort();
  state[kind+'.pos.invalidCompleter.string']=attempt(()=>{
    const {input,output}=make(true,true);
    const rl=new Interface(input,output,'abc');
    rl.close();
    return null;
  });
  state[kind+'.option.invalidCompleter.number']=attempt(()=>{
    const {input,output}=make(true,true);
    const rl=factory({input,output,completer:42});
    rl.close();
    return null;
  });
  state[kind+'.option.invalidCompleter.null']=attempt(()=>{
    const {input,output}=make(true,true);
    const rl=new Interface({input,output,completer:null});
    rl.close();
    return null;
  });
}
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{[^\r\n]*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
