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

type Case = {name:string; code?:unknown; presetExitCode?:string; explicitExit?:boolean; zeroPass?:boolean};
const cases:Case[]=[
  {name:"integer",code:42},
  {name:"numeric string",code:"42"},
  {name:"fractional",code:42.9},
  {name:"negative",code:-1},
  {name:"zero",code:0,zeroPass:true},
  {name:"ignores exitCode",code:7,presetExitCode:"13"},
  {name:"explicit exit listener",code:42,explicitExit:true},
  {name:"bypass",code:0,presetExitCode:"37",zeroPass:true},
];

function fixture(test:Case) {
  const hasCode=Object.hasOwn(test,"code");
  const code=JSON.stringify(test.code) ?? "undefined";
  const preset=test.presetExitCode===undefined?"":`process.exitCode=${JSON.stringify(test.presetExitCode)};`;
  const emit=String.raw`function emitPhase(phase) {
  if(typeof cavettoEmit==="function") {
    const text=JSON.stringify({status:"FAIL",phase});
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
  } else console.log("UNEXPECTED "+phase);
}`;
  const pass=test.zeroPass?String.raw`
if(typeof cavettoEmit==="function") {
  const text=JSON.stringify({status:"PASS"});
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",text],["insert",1,2,null]]));
} else console.log("result="+JSON.stringify({status:"PASS"}));
`:"";
  const call=test.explicitExit
    ? (hasCode?`process.exit(${code});`:"process.exit();")
    : (hasCode?`process.reallyExit(${code});`:"process.reallyExit();");
  const listener=test.explicitExit?`process.on("exit",()=>{});\n`:"";
  return `"use strict";
${emit}
${test.explicitExit?"":"process.on(\"exit\",()=>emitPhase(\"exit\"));\nprocess.on(\"beforeExit\",()=>emitPhase(\"beforeExit\"));\nPromise.resolve().then(()=>emitPhase(\"promise\"));"}
${preset}
${listener}${pass}
${call}
emitPhase("after");
`;
}

function runNode(test:Case,source:string) {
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
  const text=`${result.stderr??""}${result.stdout??""}`;
  assert.ok(!text.includes("UNEXPECTED"),name+": "+text);
  assert.ok(!text.includes('"status":"FAIL"'),name+": "+text);
  return text;
}

function nativeStatus(name:string,result:ReturnType<typeof spawnSync>) {
  const text=assertNoUnexpected(name,result);
  if(result.status===0) return 0;
  const match=text.match(/application exited with code (-?\d+)/);
  assert.ok(match,name+" native exit: "+text.slice(-500));
  return Number(match[1])&255;
}

try {
  const report:Record<string,unknown>={};
  for(const test of cases) {
    const source=fixture(test);
    const ref=runNode(test,source);
    assert.equal(ref.signal,null,test.name);
    assert.ok(ref.status!==null,test.name);
    assertNoUnexpected(test.name+" node",ref);
    const native=nativeStatus(test.name,runNative(source));
    assert.equal(native,ref.status,test.name);
    report[test.name]={node:ref.status,native};
    if(test.zeroPass) {
      const nodeText=((ref.stderr??"")+(ref.stdout??"")).includes("PASS");
      assert.ok(nodeText,test.name+" node PASS mutation");
      const nativeText=assertNoUnexpected(test.name+" native PASS",runNative(source));
      assert.ok(nativeText.includes('"status":"PASS"'),test.name+" native PASS mutation");
    }
  }
  console.log(JSON.stringify({status:"PASS",cases:cases.length,report}));
} finally {rmSync(dir,{recursive:true,force:true});}
