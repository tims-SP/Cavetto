// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-report-"));
const probe = join(dir,"report.cjs");
const script = String.raw`{
  const report = value => {
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  try {
    const fs = process.getBuiltinModule("fs");
    const path = process.getBuiltinModule("path");
    const api = process.report;
    const defaults = Object.keys(api).filter(k=>typeof api[k]!=="function").map(k=>[k,api[k]]);
    const code = fn => {
      try { fn(); return "accepted"; } catch (e) { return e.code; }
    };
    const invalid = [null,1,Symbol(),()=>{},"bad",[]].map(value=>code(()=>api.getReport(value)));
    invalid.push(code(()=>api.writeReport(null)),code(()=>api.writeReport(1)),
      code(()=>api.writeReport("x",[])),code(()=>api.writeReport("a\0b")),code(()=>{api.signal="sigusr2"}),
      code(()=>{api.directory=42}),code(()=>{api.excludeEnv=null}));
    process.env.CAVETTO_REPORT_MARKER = "local";
    const snapshot = api.getReport();
    const observed = snapshot.environmentVariables.CAVETTO_REPORT_MARKER;
    snapshot.environmentVariables.CAVETTO_REPORT_MARKER = "changed";
    const isolated = process.env.CAVETTO_REPORT_MARKER === "local";
    const header = snapshot.header;
    const usage = snapshot.resourceUsage;
    const checks = [header.processId===process.pid,header.cwd===process.cwd(),
      header.nodejsVersion===process.version,header.arch===process.arch,
      Array.isArray(header.networkInterfaces),Array.isArray(header.cpus),
      Number.isFinite(+header.dumpEventTimeStamp),Array.isArray(snapshot.libuv),
      Number.isFinite(usage.rss),Number.isFinite(usage.userCpuSeconds),
      Number.isFinite(usage.fsActivity.reads),Number.isFinite(usage.pageFaults.IORequired)];
    const error = Object.assign(new TypeError("example"),{tag:42});
    api.excludeEnv = api.excludeNetwork = true;
    const brief = r=>[r.header.reportVersion,r.header.event,r.header.trigger,
      "networkInterfaces" in r.header, "environmentVariables" in r,
      r.javascriptStack.message,r.javascriptStack.errorProperties.tag];
    const memory = brief(api.getReport(error));
    const oneline = api.getReport({stack:"one line"}).javascriptStack;
    api.directory = "unavailable/nested";
    const failedWrite = api.writeReport("missing.json");
    const directory = "reports";
    fs.mkdirSync(directory);
    api.directory = directory;
    api.filename = "default.json";
    function read(name) {
      const file = path.join(directory,name);
      const data = fs.readFileSync(file,"utf8");
      const parsed = JSON.parse(data);
      fs.unlinkSync(file);
      return [name,brief(parsed),data.trim().includes("\n")];
    }
    const pretty = read(api.writeReport(error));
    api.compact = true;
    const compact = read(api.writeReport("custom.json",error));
    const generated = api.writeReport("last.json");
    const synthetic = JSON.parse(fs.readFileSync(path.join(directory,generated),"utf8")).javascriptStack;
    report({status:"PASS",defaults,invalid,observed,isolated,checks,failedWrite,memory,oneline,pretty,compact,
      synthetic:[synthetic.message,synthetic.errorProperties.code]});
  } catch (error) { report({status:"FAIL",error:String(error),stack:error.stack}); }
}`;
type Packet = {status:string,checks:boolean[],invalid:string[]};
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{PATH:process.env.PATH, BENCH_DENY:"1", BENCH_APP_FILES:"1"}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(JSON.parse(output).payload) as Packet;
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return packet;
}
try {
  writeFileSync(probe,script);
  const ref = run(process.execPath,[probe]);
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.ok(ref.checks.every(Boolean));
  assert.ok(!ref.invalid.includes("accepted"));
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:actual.status,fields:actual.checks.length,validation:actual.invalid.length}));
} finally { rmSync(dir,{recursive:true,force:true}); }
