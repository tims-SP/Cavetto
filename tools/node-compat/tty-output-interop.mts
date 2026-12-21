// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-tty-interop-"));
const probe=join(dir,"probe with spaces.cjs");

const probeScript=String.raw`'use strict';
const util=process.getBuiltinModule("util");
const api=process.getBuiltinModule("tty");
function capture(fn){
  try{return {ok:true,value:fn()};}
  catch(error){return {ok:false,code:error?.code??null,name:error?.name??null,message:String(error?.message??error)};}
}

const isTTY=api.isatty(2);
const writeResult=capture(()=>{
  const stream=new api.WriteStream(2);
  if(!stream.isTTY)throw Error("TTY stream unexpectedly disabled");
  return typeof stream.write==="function";
});
const marker="CAVETTO_TTY_MARKER_2";
if(writeResult.ok){
  const stream=new api.WriteStream(2);
  stream.write(marker+"\n");
}
const styleCases=[
  {isTTY:true,env:{}},
  {isTTY:true,env:{FORCE_COLOR:"1"}},
  {isTTY:false,env:{FORCE_COLOR:"1"}},
  {isTTY:true,env:{FORCE_COLOR:"1",NO_COLOR:"1",NODE_DISABLE_COLORS:"1"}},
  {isTTY:true,env:{NO_COLOR:"1"}},
  {isTTY:true,env:{NODE_DISABLE_COLORS:"1"}},
  {isTTY:false,env:{}},
];
let style;
try{
  const {WriteStream}=api;
  const stream=new WriteStream(2);
  style=[];
  for(const testCase of styleCases){
    stream.isTTY=testCase.isTTY;
    process.env={TERM:"xterm-256color",...testCase.env};
    const output=util.styleText("red","test",{stream});
    style.push({isTTY:testCase.isTTY,env:testCase.env,output,ansi:output.includes("\u001b[")});
  }
}catch(error){
  style={error:{code:error?.code??null,message:String(error?.message??error)}};
}
const payload={isTTY,writeResult,style,stderr:process.stderr.isTTY===true};
const answer=JSON.stringify({status:"PASS",payload});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else{
  console.log("result="+answer);
}
`;

function shellQuote(value:string){
  if(!value.includes("'"))return `'${value}'`;
  return `'${value.replaceAll("'","'\\''")}'`;
}

function run(command:string,args:string[],options:{cwd:string,env?:NodeJS.ProcessEnv,pty?:boolean}){
  const env={...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1",...options.env};
  if(options.pty){
    const commandLine=[command,...args].map(shellQuote).join(" ");
    const r=spawnSync("script",["-qec",commandLine,"/dev/null"],{cwd:options.cwd,encoding:"utf8",timeout:15000,env});
    return r;
  }
  return spawnSync(command,args,{cwd:options.cwd,encoding:"utf8",timeout:15000,env});
}

function parseResult(r:ReturnType<typeof run>, expectWrite:boolean){
  const line=r.stdout.match(/^result=(\{.*\})\r?$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(-1000));
  assert.equal(/^CAVETTO_TTY_MARKER_2\r?$/m.test(r.stdout),expectWrite);
  const result=JSON.parse(line);
  assert.equal(result.status,"PASS");
  return result.payload;
}

try {
  writeFileSync(probe,probeScript);
  const binary=resolve(executable);
  const args=[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")];
  const grant=[...args,"--node-compat-terminal"];
  const pty={cwd:dir,pty:true};
  const ref=parseResult(run(process.execPath,[probe],pty),true);
  const actual=parseResult(run(binary,grant,pty),true);
  assert.equal(ref.isTTY,true);
  assert.equal(ref.writeResult.value,true);
  assert.equal(ref.style.length,7);
  assert.deepEqual(actual,ref);
  const denied=parseResult(run(binary,args,pty),false);
  assert.equal(denied.isTTY,false);
  assert.equal(denied.stderr,false);
  assert.equal(denied.writeResult.code,"ERR_TTY_INIT_FAILED");
  const pipe=run(binary,grant,{cwd:dir});
  assert.notEqual(pipe.status,0);
  assert.match(pipe.stderr,/requires fd 2 to be a terminal/);
  console.log(JSON.stringify({status:"PASS",styles:ref.style.length,denied:denied.writeResult.code}));
}finally{rmSync(dir,{recursive:true,force:true});}
