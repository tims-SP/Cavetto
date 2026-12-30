// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-style-text-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const util=process.getBuiltinModule('util');
const run = (label, fn) => {
  try { return {label, value: fn()}; }
  catch (e) { return {label, error: e?.name, code: e?.code, message: String(e?.message)}; }
};
const payload = {
  formats: [
    run("none", () => util.styleText("none", "t", {validateStream: false})),
    run("bold", () => util.styleText("bold", "t", {validateStream: false})),
    run("red", () => util.styleText("red", "t", {validateStream: false})),
    run("hex6", () => util.styleText("#ffcc00", "t", {validateStream: false})),
    run("hex3", () => util.styleText("#fc0", "t", {validateStream: false})),
    run("hexUpper", () => util.styleText("#AABBCC", "t", {validateStream: false})),
    run("array", () => util.styleText(["bold", "#ff0000"], "t", {validateStream: false})),
    run("arrayOrder", () => util.styleText(["#ff0000", "#00ff00"], "t", {validateStream: false})),
    run("arrayNone", () => util.styleText(["none", "#ff0000"], "t", {validateStream: false})),
  ],
  invalid: [
    run("noHash", () => util.styleText("ffcc00", "t", {validateStream: false})),
    run("badChars", () => util.styleText("#gggggg", "t", {validateStream: false})),
    run("len4", () => util.styleText("#ffcc", "t", {validateStream: false})),
    run("len5", () => util.styleText("#ffcc0", "t", {validateStream: false})),
    run("len7", () => util.styleText("#ffcc000", "t", {validateStream: false})),
    run("emptyHash", () => util.styleText("#", "t", {validateStream: false})),
    run("arrayInvalid", () => util.styleText(["bold", "#xyz"], "t", {validateStream: false})),
    run("badText", () => util.styleText("bold", 1, {validateStream: false})),
    run("badValidateStream", () => util.styleText("bold", "t", {validateStream: "yes"})),
    run("badStream", () => util.styleText("bold", "t", {stream: {}})),
  ],
  nestedClosings: run("nested", () => {
    const inner = util.styleText("#0000ff", "inner", {validateStream: false});
    const outer = util.styleText("#ff0000", "before"+inner+"after", {validateStream: false});
    const boldNested = util.styleText("bold", "a"+util.styleText("bold", "b", {validateStream: false})+"c", {validateStream: false});
    const sameMount = util.styleText("#ff0000", "a"+util.styleText("#ff0000", "b", {validateStream: false})+"c", {validateStream: false});
    const last=util.styleText("red","prefix"+inner,{validateStream:false});
    return {outer, boldNested, sameMount, last};
  }),
  streamShapes: [
    run("missingEvents", () => util.styleText("red", "t", {stream: {write(){}}})),
    run("readOnly", () => util.styleText("red", "t", {stream: {read(){}}})),
    run("webReader", () => util.styleText("red", "t", {stream: {pipeThrough(){}, getReader(){}, cancel(){}}})),
    run("webWriter", () => util.styleText("red", "t", {stream: {getWriter(){}, abort(){}}})),
    run("nodeSink", () => util.styleText("red", "t", {stream: {on(){}, write(){}, isTTY:true}})),
  ],
  streamValidationFalse: [
    run("noTTY", () => util.styleText("#ffcc00", "test", {validateStream: false, stream: {isTTY: false}})),
    run("dumbTerm", () => util.styleText("bold", "test", {validateStream: false, stream: {isTTY: false, write() {}}})),
  ],
};
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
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
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",groups:Object.keys(ref)}));
}finally{rmSync(dir,{recursive:true,force:true})}
