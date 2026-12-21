// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-actions-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {Readline}=process.getBuiltinModule('readline/promises');
const {Writable}=process.getBuiltinModule('stream');
const {setImmediate}=process.getBuiltinModule('timers/promises');
(async()=>{
const state={};
function errShape(error){
  return {name:error&&error.name,code:error&&error.code,message:error&&error.message};
}
function capture(fn){
  try{fn();return {ok:true};}
  catch(error){return {ok:false,error:errShape(error)};}
}
async function captureAsync(promise){
  try{await promise;return {ok:true};}
  catch(error){return {ok:false,error:errShape(error)};}
}
class TestWritable extends Writable{
  data='';
  _write(chunk,encoding,callback){
    this.data+=chunk.toString();
    callback();
  }
}
state.invalidConstructor=[];
{
  const writes=[];
  const x=new Readline({writable:true, on(){}, write(data,cb){writes.push(data);cb(new Error("sink"));}});
  const result=await x.cursorTo(2,null).commit();
  state.callbackResult=[writes,result?.message];
  state.moveNull=capture(()=>x.moveCursor(null,0));
}

for(const stub of [{write(){}},{writable:true,write(){}},{writable:false,write(){}}]){
  state.invalidConstructor.push(capture(()=>new Readline(stub)));
}
state.autoOptions=[null,false,true,0,'no',{}].map(autoCommit=>capture(()=>new Readline(new TestWritable(),{autoCommit})));
state.bounds=[-2,2,1.1,NaN,Infinity].map(dir=>capture(()=>new Readline(new TestWritable()).clearLine(dir)));

for(const label of ['undefined','null','zero','one','bigint','fraction','NaN','Infinity','true','false','symbol','empty','string','array','object','function']){
  let arg;
  switch(label){
    case 'undefined':arg=undefined;break;
    case 'null':arg=null;break;
    case 'zero':arg=0;break;
    case 'one':arg=1;break;
    case 'bigint':arg=1n;break;
    case 'fraction':arg=1.1;break;
    case 'NaN':arg=NaN;break;
    case 'Infinity':arg=Infinity;break;
    case 'true':arg=true;break;
    case 'false':arg=false;break;
    case 'symbol':arg=Symbol();break;
    case 'empty':arg='';break;
    case 'string':arg='1';break;
    case 'array':arg=[];break;
    case 'object':arg={};break;
    case 'function':arg=()=>{};break;
  }
  state.invalidConstructor.push([label,capture(()=>new Readline(arg))]);
}
{
  const writable=new TestWritable();
  const readline=new Readline(writable);
  state.clearScreenDownCommit=[];
  writable.data='';
  await readline.clearScreenDown().commit();
  state.clearScreenDownCommit.push(writable.data);
  await readline.clearScreenDown().commit();
  state.clearScreenDownCommit.push(writable.data);
  writable.data='';
  await readline.clearScreenDown().rollback();
  state.clearScreenDownRollback=writable.data;
  state.clearLine=[];
  for(const dir of [-1,1,0,-1]){
    writable.data='';
    await readline.clearLine(dir).commit();
    state.clearLine.push([dir,writable.data]);
  }
  writable.data='';
  await readline.clearLine(0,null).commit();
  state.clearLineNull=writable.data;
  state.moveCursor=[];
  for(const set of [[0,0,' '],[1,0,' '],[-1,0,' '],[0,1,' '],[0,-1,' '],[1,1,' '],[-1,1,' '],[-1,-1,' '],[1,-1,' ']]){
    writable.data='';
    await readline.moveCursor(set[0],set[1]).commit();
    const first=writable.data;
    writable.data='';
    await readline.moveCursor(set[0],set[1]).commit();
    const second=writable.data;
    state.moveCursor.push([set[0],set[1],first,second]);
  }
  await readline.moveCursor(1,1,null).commit();
  state.cursorInvalid=[];
  const invalidCursor=[undefined,null,true,false,Symbol(),'','1',[],{},()=>{}];
  for(const value of invalidCursor){
    const label=describe(value);
    state.cursorInvalid.push([label,capture(()=>readline.cursorTo(value))]);
  }
  writable.data='';
  state.cursorInvalid.push(['ab',capture(()=>readline.cursorTo('a','b'))]);
  state.cursorInvalid.push(['a1',capture(()=>readline.cursorTo('a',1))]);
  state.cursorInvalid.push(['1a',capture(()=>readline.cursorTo(1,'a'))]);
  state.cursorInvalidData=writable.data;
  state.cursorOk=[];
  writable.data='';
  await readline.cursorTo(1).commit();
  state.cursorOk.push(['x',writable.data]);
  writable.data='';
  await readline.cursorTo(1,2).commit();
  state.cursorOk.push(['xy',writable.data]);
  await readline.cursorTo(1,2).commit();
  state.cursorOk.push(['xy2',writable.data]);
  writable.data='';
  await readline.cursorTo(1).cursorTo(1,2).commit();
  state.cursorOk.push(['chain',writable.data]);
  writable.data='';
  await readline.cursorTo(1).commit();
  state.cursorOk.push(['x2',writable.data]);
  state.cursorRange=[];
  for(const value of [1.1,NaN,Infinity]){
    state.cursorRange.push(['x',String(value),capture(()=>readline.cursorTo(value))]);
    state.cursorRange.push(['y',String(value),capture(()=>readline.cursorTo(1,value))]);
  }
  state.cursorRange.push(['xy',capture(()=>readline.cursorTo(NaN,NaN))]);
}
function describe(value){
  if(value===undefined)return 'undefined';
  if(value===null)return 'null';
  if(typeof value==='symbol')return 'symbol';
  if(typeof value==='function')return 'function';
  if(typeof value==='string')return 'string:'+value;
  if(typeof value==='boolean')return 'boolean:'+value;
  if(Array.isArray(value))return 'array';
  if(typeof value==='object')return 'object';
  return typeof value+':'+String(value);
}
{
  const error=new Error('write failure');
  const writable=new class extends Writable{
    _write(){throw error;}
  }();
  const readline=new Readline(writable);
  const result=await captureAsync(readline.cursorTo(1).commit());
  state.writeError=result;
  state.writeErrorSameName=result.error.name===error.name;
  state.writeErrorSameMessage=result.error.message===error.message;
}
{
  const writable=new TestWritable();
  const readline=new Readline(writable,{autoCommit:true});
  await readline.clearScreenDown();
  await setImmediate();
  state.autoClearScreenDown=writable.data;
}
{
  const writable=new TestWritable();
  const readline=new Readline(writable,{autoCommit:true});
  state.autoClearLine=[];
  for(const dir of [-1,1,0]){
    writable.data='';
    readline.clearLine(dir);
    await setImmediate();
    state.autoClearLine.push([dir,writable.data]);
  }
}
{
  const writable=new TestWritable();
  const readline=new Readline(writable,{autoCommit:true});
  state.autoMoveCursor=[];
  for(const set of [[0,0],[1,0],[-1,0],[0,1],[0,-1],[1,1],[-1,1],[-1,-1],[1,-1]]){
    writable.data='';
    readline.moveCursor(set[0],set[1]);
    await setImmediate();
    state.autoMoveCursor.push([set[0],set[1],writable.data]);
  }
}
{
  const writable=new TestWritable();
  const readline=new Readline(writable,{autoCommit:true});
  state.autoCursorTo=[];
  for(const set of [[1,undefined],[1,2]]){
    writable.data='';
    readline.cursorTo(set[0],set[1]);
    await setImmediate();
    state.autoCursorTo.push([set[0],set[1]===undefined?'undefined':set[1],writable.data]);
  }
}
{
  const order=[];
  const writable=new TestWritable();
  const readline=new Readline(writable,{autoCommit:true});
  readline.clearLine(0);
  process.nextTick(()=>order.push('nextTick'));
  setImmediate().then(()=>order.push('immediate'));
  await setImmediate();
  state.autoOrder=order;
  state.autoOrderData=writable.data;
}
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);
})();`;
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
