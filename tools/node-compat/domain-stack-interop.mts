// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-domain-"));
const probe = join(dir,"entry.cjs");
const entryName = probe;
const script = String.raw`Error.stackTraceLimit = Infinity;
function firstCaller() { process.getBuiltinModule("domain"); }
function secondCaller() { process.getBuiltinModule("domain"); }
const report = value => {
  const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
  if (typeof cavettoEmit === "function") {
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
  } else console.log("result="+json);
};
try {
  firstCaller();
  secondCaller();
  let error;
  try { process.setUncaughtExceptionCaptureCallback(() => {}); } catch (e) { error = e; }
  const code = error?.code;
  const stack = String(error?.stack ?? "");
  const suffix = stack.slice(stack.indexOf("-".repeat(40)) + 40);
  report({status:"PASS",code,hasDashes:stack.includes("-".repeat(40)),suffix});
} catch (e) { report({status:"FAIL",message:String(e)}) }`;
type Packet = {status:string; code:string; hasDashes:boolean; suffix:string};
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, NODE_OPTIONS:"", BENCH_DENY:"1", BENCH_APP_FILES:"1",
      BENCH_NODE_ENTRY_ARGV:JSON.stringify([entryName])}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(JSON.parse(output).payload) as Packet;
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return packet;
}
try {
  writeFileSync(probe,script);
  const ref = run(process.execPath,[probe]);
  assert.equal(ref.code,"ERR_DOMAIN_CANNOT_SET_UNCAUGHT_EXCEPTION_CAPTURE");
  assert.equal(ref.hasDashes,true);
  assert.ok(ref.suffix.includes("at firstCaller ("+entryName+":"),ref.suffix);
  assert.ok(!ref.suffix.includes("secondCaller"),ref.suffix);
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(actual.code,ref.code);
  assert.equal(actual.hasDashes,true);
  assert.ok(actual.suffix.includes("at firstCaller ("+entryName+":"),actual.suffix);
  assert.ok(!actual.suffix.includes("secondCaller"),actual.suffix);
  console.log(JSON.stringify({status:actual.status,code:actual.code}));
} finally { rmSync(dir,{recursive:true,force:true}); }
