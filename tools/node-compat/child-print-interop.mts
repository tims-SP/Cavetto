// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import programs from "./precompiled-programs.cjs";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-child-print-"));

const cmd1=["-pe","const x=3; x+2"],cmd2=["-pe","1 + 2"],cmd3=["-e",'process.stdout.write("done")'],
  cmd4=["-e","process.exit(9)"],cmd5=["-e",'setImmediate(()=>process.stdout.write("bad")).unref()'];
const commands=[cmd1,cmd2,cmd3,cmd4,cmd5];

const probe=String.raw`'use strict';
const {spawnSync}=process.getBuiltinModule("child_process");
const commands=${JSON.stringify(commands)};
const results=commands.map(args=>{
  const r=spawnSync(process.execPath,args,{encoding:"utf8",timeout:3000});
  return {args,status:r.status,signal:r.signal,stdout:r.stdout,stderr:r.stderr,error:r.error?.code??null};
});
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify({results})});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;

const deniedScript=String.raw`'use strict';
const {spawnSync}=process.getBuiltinModule("child_process");
const state={};
const r=spawnSync(process.execPath,["-pe","1 + 3"]);
state.syncError=r.error?.code??null;
state.syncStatus=r.status;
const r2=spawnSync(process.execPath,[...${JSON.stringify(cmd1)},"extra"]);
state.argsError=r2.error?.code??null;
state.argsStatus=r2.status;
const r3=spawnSync(process.execPath,["-e","console.log('nope')"]);
state.codeError=r3.error?.code??null;
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;

const table=join(dir,"programs.json");
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:60000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_NODE_PROGRAMS:table,BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const payload=JSON.parse(JSON.parse(line).payload);
  return payload.results??payload;
}
try{
  await assert.rejects(programs.compilePrograms("/app/main.cjs",[cmd1,cmd1]),/Duplicate/);
  await assert.rejects(programs.compilePrograms("/app/main.cjs",[["-e","1","extra"]]),/fixed eval/);
  await assert.rejects(programs.compilePrograms("/app/main.cjs",[["-e","require('./file')"]]),/Unsupported child import/);
  writeFileSync(table,JSON.stringify(await programs.compilePrograms("/app/main.cjs",commands)));
  writeFileSync(join(dir,"entry.cjs"),probe);
  const ref=run(process.execPath,[join(dir,"entry.cjs")],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),join(dir,"entry.cjs"),join(dir,"app")],dir);
  assert.equal(actual.length,5);
  for(let i=0;i<ref.length;i++){
    assert.deepEqual(actual[i],ref[i],`command ${i}`);
    assert.equal(actual[i].status>=0,true,`command ${i} timed out`);
  }
  assert.equal(ref[0].stdout,"5\n");
  assert.equal(ref[1].stdout,"3\n");
  assert.equal(ref[2].stdout,"done");
  assert.equal(ref[3].status,9);
  assert.equal(ref[4].stdout,"");

  writeFileSync(join(dir,"denied.cjs"),deniedScript);
  const expected={syncError:"EACCES",syncStatus:null,argsError:"EACCES",argsStatus:null,codeError:"EACCES"};
  const deniedActual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),join(dir,"denied.cjs"),join(dir,"app-denied")],dir);
  assert.deepEqual(deniedActual,expected);
  console.log(JSON.stringify({status:"PASS",commands:ref.length,denied:deniedActual.argsError}));
}finally{rmSync(dir,{recursive:true,force:true})}
