// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-assert-failure-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
function run(){
  const state=[];
  for(const id of ["assert","assert/strict"]){
    const mod=process.getBuiltinModule(id);
    const inputs=[
      ["noargs",[]],
      ["message",["boom"]],["null",[null]],["false",[false]],["empty",[""]],["number",[42]],
      ["error",[new Error("custom-err")]],
      ["ifErrorNull",[null]],
      ["ifErrorUndefined",[undefined]],
      ["ifErrorFalse",[false]],
      ["ifErrorTypeError",[new TypeError("type-err")]],
      ["ifErrorEmpty",[""]],
      ["ifErrorMalformedStack",[(()=>{const e=new Error("malformed");e.stack="not a stack";return e;})()]],
    ];
    for(const [label,args] of inputs){
      const input=args[0];
      const isIfError=label.startsWith("ifError");
      try{
        mod[isIfError?"ifError":"fail"](...args);
        state.push([id,label,"returned"]);
      }catch(err){
        state.push([id,label,{name:err.name,code:err.code,message:err.message,operator:err.operator,
          generated:err.generatedMessage,identity:err===input,actualSame:err.actual===input,
          stackHasMessage:err instanceof mod.AssertionError && err.stack.includes(err.message)}]);
      }
    }
  }
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
}
run();`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
