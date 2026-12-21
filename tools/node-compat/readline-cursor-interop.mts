// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-cursor-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';

const readline=process.getBuiltinModule('readline');
function inspect(fn){
  try{return {status:'ok',value:fn()};}
  catch(e){return {status:'throw',name:e.name,code:e.code,message:e.message};}
}
function stubStream(){
  const s={data:'',chunks:[]};
  s.write=function(chunk){s.chunks.push(String(chunk));s.data+=String(chunk);return false;};
  return s;
}
function order(){
  const events=[];
  return new Promise((resolve)=>{
    readline.cursorTo(null,1,2,(err)=>events.push(['cb',err===null]));
    readline.moveCursor(stubStream(),0,0,(err)=>events.push(['move',err===null]));
    events.push('sync');
    process.nextTick(()=>events.push('tick'));
    setImmediate(()=>{events.push('imm');resolve(events);});
  });
}
const state={};
const w=stubStream();
state.clearScreenDown={ret:inspect(()=>readline.clearScreenDown(w)).status,data:w.data};
w.chunks=[];w.data='';
state.clearScreenDownCb=inspect(()=>readline.clearScreenDown(w,null));
w.chunks=[];w.data='';
const nullCalls=[];
state.clearScreenDownNull=inspect(()=>{readline.clearScreenDown(null,(e)=>nullCalls.push(e));return true;});
state.clearScreenDownUndef=inspect(()=>readline.clearScreenDown(undefined));
state.clearScreenDownNullErr=nullCalls;
w.chunks=[];w.data='';
state.clearLineNeg={ret:readline.clearLine(w,-1),data:w.data};
w.chunks=[];w.data='';
state.clearLinePos={ret:readline.clearLine(w,1),data:w.data};
w.chunks=[];w.data='';
state.clearLineZero={ret:readline.clearLine(w,0),data:w.data};
state.clearLineInvalidCb=inspect(()=>readline.clearLine(w,0,null));
state.clearLineNull=inspect(()=>readline.clearLine(null,0));
state.clearLineUndef=inspect(()=>readline.clearLine(undefined,0));
const move=[ [0,0],[1,0],[-1,0],[0,1],[0,-1],[1,1],[-1,1],[-1,-1],[1,-1] ];
state.moveCursor=[];
for(const [x,y] of move){
  w.chunks=[];w.data='';
  const r=readline.moveCursor(w,x,y);
  state.moveCursor.push({x,y,ret:r,data:w.data});
}
state.moveCursorInvalidCb=inspect(()=>readline.moveCursor(w,1,1,null));
state.moveCursorNull=inspect(()=>readline.moveCursor(null,1,1));
state.moveCursorUndef=inspect(()=>readline.moveCursor(undefined,1,1));
state.cursorToNull=inspect(()=>readline.cursorTo(null));
state.cursorToUndef=inspect(()=>readline.cursorTo());
state.cursorToNullCb=inspect(()=>readline.cursorTo(null,1,1));
w.chunks=[];w.data='';
state.cursorToStrX={ret:readline.cursorTo(w,'a'),data:w.data};
w.chunks=[];w.data='';
state.cursorToStrXY={ret:readline.cursorTo(w,'a','b'),data:w.data};
w.chunks=[];w.data='';
state.cursorToStrXNumY=inspect(()=>readline.cursorTo(w,'a',1));
w.chunks=[];w.data='';
state.cursorToNumXStrY={ret:readline.cursorTo(w,1,'a'),data:w.data};
w.chunks=[];w.data='';
state.cursorToX1={ret:readline.cursorTo(w,1),data:w.data};
w.chunks=[];w.data='';
state.cursorToX1Y2={ret:readline.cursorTo(w,1,2),data:w.data};
state.cursorToInvalidCb=inspect(()=>readline.cursorTo(w,1,1,null));
state.precedence=inspect(()=>readline.cursorTo(w,NaN,NaN,null));
state.cursorToNanX=inspect(()=>readline.cursorTo(w,NaN));
state.cursorToNanY=inspect(()=>readline.cursorTo(w,1,NaN));
state.cursorToNanXY=inspect(()=>readline.cursorTo(w,NaN,NaN));
state.cursorToMissingX=inspect(()=>readline.cursorTo(w));
state.cursorToMissingXNull=inspect(()=>readline.cursorTo(null));
state.cursorToMissingXY=inspect(()=>readline.cursorTo(w,undefined,1));
order().then((events)=>{
  state.asyncOrder=events;
  const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
  if(typeof cavettoEmit==='function'){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
});
`;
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
