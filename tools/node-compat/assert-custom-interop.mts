// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-assert-custom-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const assertModule=process.getBuiltinModule('assert');
const {Assert}=assertModule;

function failure(fn,actual,expected){
  try{
    fn(actual,expected);
    return {status:"PASS"};
  }catch(err){
    const out={status:"FAIL",code:err.code};
    if(err&&typeof err==="object"){
      out.name=err.name;
      out.message=typeof err.message==="string"?err.message:undefined;
      out.operator=err.operator;
      out.generatedMessage=err.generatedMessage;
      out.diff=err.diff;
    }
    return out;
  }
}

const instances={
  top:assertModule,
  strict:new Assert(),
  nonStrict:new Assert({strict:false}),
  full:new Assert({diff:"full"}),
  simple:new Assert({diff:"simple",strict:false}),
};

// Called with an actual failing pair; error identity checked separately.
const objA={a:1,b:{c:2}};
const objB={a:1,b:{c:3}};
const primA="left";
const primB="right";
const emptyActual="";
const emptyExpected="x";

const customPairs=[
  ["object",objA,objB],
  ["primitive",primA,primB],
  ["emptyString",emptyActual,emptyExpected],
  ["flagDiff",/aa/gim,/aa/im],
];

const messages=[
  ["none"],
  ["explicit","custom message"],
  ["empty",""],
  ["multiline","line one\nline two"],
];

const methods=["strictEqual","deepStrictEqual","partialDeepStrictEqual"];
const state={};

for(const [instanceName,inst] of Object.entries(instances)){
  for(const method of methods){
    for(const [pairName,a,b] of customPairs){
      for(const [msgName,msg] of messages){
        const key=instanceName+"."+method+"."+pairName+"."+msgName;
        state[key]=msg===undefined
          ? failure((x,y)=>inst[method](x,y),a,b)
          : failure((x,y)=>inst[method](x,y,msg),a,b);
      }
    }
  }
}

// Error identity for a custom message: the thrown AssertionError must be the
// exact Error object supplied (not a copy or wrapper).
{
  const supplied=new Error("supplied error");
  const key="identity.suppliedError";
  try{
    const inst=new Assert();
    inst.strictEqual(1,2,supplied);
    state[key]={status:"PASS"};
  }catch(err){
    state[key]={
      status:"FAIL",
      code:err.code,
      name:err.name,
      message:err.message,
      operator:err.operator,
      generatedMessage:err.generatedMessage,
      diff:err.diff,
      sameError:err===supplied,
      actualType:typeof err.actual,
      expectedType:typeof err.expected,
    };
  }
}
{
  const supplied=new Error("");
  const key="identity.emptyError";
  try{
    const inst=new Assert();
    inst.deepStrictEqual({a:1},{a:2},supplied);
    state[key]={status:"PASS"};
  }catch(err){
    state[key]={
      status:"FAIL",
      code:err.code,
      name:err.name,
      message:err.message,
      operator:err.operator,
      generatedMessage:err.generatedMessage,
      diff:err.diff,
      sameError:err===supplied,
    };
  }
}
{
  const supplied=new Error("partial");
  const key="identity.partialDeepStrictEqual";
  try{
    const inst=new Assert();
    inst.partialDeepStrictEqual({a:1,b:2},{a:2},supplied);
    state[key]={status:"PASS"};
  }catch(err){
    state[key]={
      status:"FAIL",
      code:err.code,
      name:err.name,
      message:err.message,
      operator:err.operator,
      generatedMessage:err.generatedMessage,
      diff:err.diff,
      sameError:err===supplied,
    };
  }
}

const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else{
  console.log("result="+answer);
}`;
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
  assert.equal(ref["top.partialDeepStrictEqual.object.explicit"].status,"FAIL");
  assert.equal(ref["identity.suppliedError"].sameError,true);
  assert.equal(ref["identity.emptyError"].sameError,true);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
