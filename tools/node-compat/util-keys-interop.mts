// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-util-keys--"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
{
  const util = process.getBuiltinModule("util");
  const origKeys = Object.keys;
  const origInspect = util.inspect;
  const origFormat = util.format;
  const origFormatWithOptions = util.formatWithOptions;
  const unexpected = function(){ throw new Error("unexpected keys"); };
  const trace = [];
  let keysReplaced = false;
  try {
    Object.keys = unexpected;
    keysReplaced = Object.keys === unexpected;
    const o = {};
    const nested = {a:[1,2],b:{c:3}};
    const arr = [1,"x",null];
    const legacy = util.inspect({a:1,b:[2,3]},true);
    trace.push(String(util.inspect(o)));
    trace.push(String(util.inspect(nested)));
    trace.push(String(util.inspect(arr)));
    trace.push(String(util.inspect({a:1,b:[2,3]},{compact:false})));
    trace.push(String(legacy));
    trace.push(String(util.format("%O",o)));
    trace.push(String(util.formatWithOptions({colors:false},"%O",nested)));
    const sym = Symbol.for("nodejs.util.inspect.custom");
    const customObj = {};
    customObj[sym] = function(){ return "CUSTOM_INSPECT"; };
    trace.push(String(util.inspect(customObj)));
    trace.push(String(util.inspect(customObj)));
    trace.push(String(Object.keys === unexpected));
  } finally {
    Object.keys = origKeys;
  }
  trace.push(String(util.inspect === origInspect));
  trace.push(String(util.format === origFormat));
  trace.push(String(util.formatWithOptions === origFormatWithOptions));
  trace.push(String(Object.keys === origKeys));
  trace.push(String(keysReplaced));
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(trace)});if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));else console.log("result="+answer);
}
`;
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
  assert.equal(ref[0],"{}");
  assert.deepEqual(ref.slice(-8),["CUSTOM_INSPECT","CUSTOM_INSPECT",...Array(6).fill("true")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
