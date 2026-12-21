// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-frames-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`function named(options) { return getCallSites(1,options)[0] }
const {getCallSites}=process.getBuiltinModule('util');
function nested(n,count) { if(n)return nested(n-1,count); return getCallSites(count) }
const report = value => {
  const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
  if (typeof cavettoEmit === "function") {
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
  } else console.log("result="+json);
};
try {
  const shapes = [undefined,{sourceMap:true},{sourceMap:false}].map(options=>{
    const frame = named(options);
    const {scriptName,scriptId,...fields}=frame;
    const path = scriptName.endsWith('/orig.ts') ? 'orig.ts' : scriptName === process.argv[1] ? 'entry.cjs' : scriptName;
    const props=Object.values(Object.getOwnPropertyDescriptors(frame));
    return {fields,path,keys:Object.keys(frame),nullProto:Object.getPrototypeOf(frame)===null,
      validId:typeof scriptId==="string"&&/^\d+$/.test(scriptId),
      regular:props.every(p=>p.configurable&&p.writable&&p.enumerable)};
  });
  const errors = [[3.6],[201],[0.5],[-1],[0],[-0],[NaN],[Infinity],[1e12],["2"],[null],[[]],[{},{}],[10,10],[{sourceMap:1}],[1,{sourceMap:null}]].map(args=>{
    try{getCallSites(...args);return "missing"}catch(e){return [e.name,e.code,e.message]}
  });
  const counts=[undefined,{},1,3,200].map(n=>nested(205,n).length);
  const frames=nested(7,5);
  const same=frames.every(f=>f.scriptId===frames[0].scriptId&&f.functionName==="nested");
  report({status:"PASS",shapes,counts,errors,same,arity:getCallSites.length,
    alias:getCallSites===process.getBuiltinModule("sys").getCallSites});
} catch(e) {report({status:"FAIL",message:String(e)})}`;
const data = JSON.stringify({version:3,sources:["orig.ts"],names:["original"],mappings:"AAEIA"});
type Packet = {status:string; counts:number[]; shapes:{path:string}[];errors:string[]};
function run(cmd:string, args:string[], enabled:boolean) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, NODE_OPTIONS:"", BENCH_DENY:"1", BENCH_APP_FILES:"1",
      BENCH_SOURCE_MAPS:enabled?"1":"0", BENCH_NODE_ENTRY_ARGV:'["/app/entry.cjs"]'}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(JSON.parse(output).payload) as Packet;
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return packet;
}
try {
  for (const enabled of [true, false]) {
    writeFileSync(probe,script+"\n//# sourceMappingURL=data:application/json;base64,"+Buffer.from(data).toString("base64"));
    const ref = run(process.execPath,enabled ? ["--enable-source-maps",probe] : [probe],enabled);
    assert.deepEqual(ref.counts,[10,10,1,3,200]);
    assert.equal(ref.shapes[0]?.path, enabled?"orig.ts":"entry.cjs");
    assert.equal(ref.shapes[2]?.path,"entry.cjs");
    const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],enabled);
    assert.deepEqual(actual,ref);
    console.log(JSON.stringify({status:actual.status,enabled,errors:actual.errors.length}));
  }
} finally { rmSync(dir,{recursive:true,force:true}); }
