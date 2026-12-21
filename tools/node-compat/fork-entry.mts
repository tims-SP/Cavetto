// Spec: docs/specs/node-compat.md
// Exercise both sides of the host's exact-argv grant in one application.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected the node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-fork-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`{
  const {fork} = process.getBuiltinModule("child_process");
  function report(result) {
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",JSON.stringify(result)],["insert",1,2,null]]));
  }
  if (process.argv[2] === "valid") {
    process.getBuiltinModule("fs").writeSync(1,Buffer.from("entry child\n"));
    report({status:"PASS"});
  } else {
    const child = fork(process.argv[1],["invalid"],{silent:true});
    child.once("spawn",()=>report({status:"FAIL",error:"Unexpected launch"}));
    child.once("error",error=>{
      const valid = fork(process.argv[1],["valid"],{silent:true});
      let output = "";
      const events = [];
      valid.stdout.on("data",s=>output+=s);
      valid.on("spawn",()=>events.push("spawn"));
      valid.on("exit",code=>events.push("exit "+code));
      valid.on("error",err=>report({status:"FAIL",error:err.code}));
      valid.on("close",code=>{
        events.push("close "+code);
        setImmediate(()=>report({status:"PASS",output,events,denied:error.code}));
      });
    });
  }
}`;
try {
  writeFileSync(probe,script);
  const run = spawnSync(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"state")],{
    cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env,BENCH_DENY:"1",BENCH_APP_FILES:"1",BENCH_NODE_ENTRY_ARGV:'["/entry.cjs","valid"]'},
  });
  const result = run.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(run.status === 0 && result,run.error?.message ?? (run.stdout+run.stderr).slice(0,1200));
  assert.deepEqual(JSON.parse(result),{status:"PASS",denied:"EACCES",output:"entry child\n",
    events:["spawn","exit 0","close 0"]});
  console.log(result);
} finally {rmSync(dir,{recursive:true,force:true});}
