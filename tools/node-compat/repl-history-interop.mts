// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-repl-terminal-history-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {PassThrough}=process.getBuiltinModule('stream');
const {start}=process.getBuiltinModule('repl');
function run(){
  return new Promise((resolve,reject)=>{
    try{
      const input=new PassThrough();
      const output=new PassThrough();
      output.resume();
      const snapshots=[];
      const rl=start({
        input,
        output,
        terminal:true,
        prompt:"> ",
        eval(code,context,filename,cb){cb(null,undefined);},
      });
      rl.on('history',value=>{snapshots.push(Array.from(value));});
      const state={history:null,snapshots:null,error:null};
      rl.once('error',error=>{state.error={name:error.name,message:error.message};});
      output.on('data',()=>{});
      const finish=()=>{
        try{
          state.history=rl.history.slice();
          rl.close();
          state.snapshots=snapshots.map(entry=>entry.slice());
          if(typeof cavettoEmit==='function'){
            cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",JSON.stringify({status:'PASS',payload:JSON.stringify(state)})],["insert",1,2,null]]));
          }else console.log("result="+JSON.stringify({status:'PASS',payload:JSON.stringify(state)}));
          resolve();
        }catch(error){reject(error);}
      };
      input.write('abc\n');
      input.write('def\n');
      setImmediate(finish);
    }catch(error){reject(error);}
  });
}
run();`;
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
  assert.deepEqual(ref.history,["def","abc"]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:1}));
}finally{rmSync(dir,{recursive:true,force:true})}
