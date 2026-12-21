// Spec: docs/specs/node-compat.md
// process.reallyExit terminates only the active JS instance without emitting
// beforeExit or exit. The same static fixture runs under Node 24 and node_async.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, , exe,checkout]=process.argv;
if(!exe || !checkout || process.versions.node!=="24.24.0") throw Error("Expected node_async, Node checkout and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-really-exit-"));
const outfile=join(dir,"entry.cjs");

type Case = {name:string; code?:unknown; presetExitCode?:string; explicitExit?:boolean; exitListenerCode?:string; zeroPass?:boolean};
const cases:Case[]=[
  {name:"integer",code:42},
  {name:"numeric string",code:"42"},
  {name:"fractional",code:42.9},
  {name:"negative",code:-1},
  {name:"zero",code:0,zeroPass:true},
  {name:"ignores exitCode",code:7,presetExitCode:"13"},
  {name:"explicit exit listener",code:42,explicitExit:true,exitListenerCode:"process.exitCode=17;"},
  {name:"explicit exit listener sees custom code",code:42,explicitExit:true,exitListenerCode:'process.exitCode=(typeof process.exitCode==="number"&&process.exitCode>0)?process.exitCode+5:19;'},
  {name:"bypass",code:0,presetExitCode:"37",zeroPass:true},
  {name:"omitted argument",presetExitCode:"37",zeroPass:true},
  {name:"wrap around",code:256},
  {name:"wrapped numeric string",code:"256"},
  {name:"wrapped negative",code:-255},
  {name:"nonnumeric string",code:"abc",zeroPass:true},
];

function fixture(test:Case) {
  const hasCode=Object.hasOwn(test,"code");
  const code=JSON.stringify(test.code) ?? "undefined";
  const preset=test.presetExitCode===undefined?"":`process.exitCode=${JSON.stringify(test.presetExitCode)};`;
  const emit=String.raw`function emitText(text) {
  if(typeof cavettoEmit==="function") {
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
  } else console.log("result="+text);
}
function emitPhase(phase) {
  if(typeof cavettoEmit==="function") {
    const text=JSON.stringify({status:"FAIL",phase});
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
  } else console.log("UNEXPECTED "+phase);
}`;
  const pass=test.zeroPass?`
emitText(JSON.stringify({status:"PASS"}));
`:"";
  const call=test.explicitExit
    ? (hasCode?`process.exit(${code});`:"process.exit();")
    : (hasCode?`process.reallyExit(${code});`:"process.reallyExit();");
  const listener=test.explicitExit?(test.exitListenerCode
    ? `process.on("exit",()=>{${test.exitListenerCode}});\n`
    : `process.on("exit",()=>{});\n`):"";
  return `"use strict";
${emit}
${test.explicitExit?"":String.raw`process.on("exit",()=>emitPhase("exit"));
process.on("beforeExit",()=>emitPhase("beforeExit"));
Promise.resolve().then(()=>emitPhase("promise"));
`}
${preset}
${listener}${pass}
${call}
emitPhase("after");
`;
}

function runNode(source:string) {
  writeFileSync(outfile,source);
  return spawnSync(process.execPath,[outfile],{cwd:dir,encoding:"utf8",timeout:15000,env:{...process.env,BENCH_DENY:"1"}});
}

function runNative(source:string) {
  writeFileSync(outfile,source);
  return spawnSync(resolve(exe!),[join(import.meta.dirname,"dist/bootstrap.js"),outfile,join(dir,"app")],{
    cwd:dir,encoding:"utf8",timeout:15000,env:{...process.env,BENCH_DENY:"1"},
  });
}

function assertNoUnexpected(name:string,result:ReturnType<typeof spawnSync>) {
  assert.equal(result.signal,null,name);
  assert.equal(result.error,undefined,name+": "+result.error?.message);
  assert.equal(typeof result.pid,"number",name);
  const text=`${result.stderr??""}${result.stdout??""}`;
  assert.ok(!text.includes("UNEXPECTED"),name+": "+text);
  assert.ok(!text.includes('"status":"FAIL"'),name+": "+text);
  return text;
}

function nativeStatus(name:string,result:ReturnType<typeof spawnSync>) {
  const text=assertNoUnexpected(name,result);
  const match=result.status===0?null:text.match(/application exited with code (-?\d+)/);
  if(result.status!==0) assert.ok(match,name+" native exit: "+text.slice(-500));
  return Number(match?.[1]??0)&255;
}

try {
  const report:Record<string,unknown>={};
  for(const test of cases) {
    const source=fixture(test);
    const ref=runNode(source);
    assert.equal(ref.signal,null,test.name);
    assert.equal(ref.error,undefined,test.name+": "+ref.error?.message);
    assert.ok(ref.status!==null,test.name);
    const refText=assertNoUnexpected(test.name+" node",ref);
    const nativeRun=runNative(source);
    assert.equal(nativeRun.signal,null,test.name);
    assert.equal(nativeRun.error,undefined,test.name+": "+nativeRun.error?.message);
    const native=nativeStatus(test.name,nativeRun);
    assert.equal(native,ref.status,test.name);
    report[test.name]={node:ref.status,native};
    if(test.zeroPass) {
      assert.equal(ref.status,0,test.name);
      assert.ok(refText.includes('"status":"PASS"'),test.name+" node PASS mutation");
      const nativeText=assertNoUnexpected(test.name+" native PASS",nativeRun);
      assert.ok(nativeText.includes('"status":"PASS"'),test.name+" native PASS mutation");
    }
  }
  console.log(JSON.stringify({status:"PASS",cases:cases.length,report}));
} finally {rmSync(dir,{recursive:true,force:true});}
