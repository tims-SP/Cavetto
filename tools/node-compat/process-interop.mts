// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {build} from "esbuild";
import config from "./build.cjs";

const [, , exe,checkout]=process.argv;
if(!exe || !checkout || process.versions.node!=="24.24.0") throw Error("Expected node_async, Node checkout and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-process-"));
const here=import.meta.dirname;
const outfile=join(dir,"entry.cjs");
const entry="/app/entry.cjs";
function run(command:string,args:string[]) {
  const run=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:10000,env:{
    ...process.env,BENCH_DENY:"1",BENCH_NODE_ENTRY_ARGV:JSON.stringify([entry,"child"]),
  }});
  assert.equal(run.status,0,run.error?.message??(run.stderr+run.stdout).slice(-750));
  return run.stdout;
}
function native(expectRevocation = false) {
  const out=run(resolve(exe!),[join(here,"dist/bootstrap.js"),outfile,join(dir,"app")]);
  if (expectRevocation) {
    assert.match(out, /^before_revoke=\{.*\}\nprocess_revoked=true$/m);
  }
  const line=out.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(line,out.slice(-400));
  const value=JSON.parse(line);
  assert.equal(value.status,"PASS");
  return value.payload;
}
const handoff=String.raw`
  globalThis.__cavettoReceive=require("./standalone-entry.ts").onIdle;
  const pending=JSON.stringify({status:"OFFICIAL_BODY_DONE"});
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",pending],["insert",1,2,null]]));
`;
const driver=handoff+String.raw`
  process.on("exit",code=>{
    const result=JSON.stringify({status:code?"FAIL":"PASS"});
    cavettoEmit(JSON.stringify([["text",2,result]]));
  });
`;
const probe=String.raw`"use strict";
  const flags=process.allowedNodeEnvironmentFlags;
  const iterated=[];
  flags.forEach((v,k,s)=>iterated.push(v===k && s===flags ? v : null));
  const cases=[null,1,{},false,..."-r --r --inspect=0 r=x --x x".split(" ")];
  for(const name of flags) {
    const bare=name.replace(/^--?/,"");
    cases.push(name,bare,name.replaceAll("-","_"),bare.replaceAll("-","_"),name+"=x",bare+"=x");
  }
  const main=process.mainModule;
  const mod=process.getBuiltinModule("module");
  const config=process.config;
  let readonly=false;
  try { config.variables=42; } catch(e) {readonly=e instanceof TypeError;}
  const report={
    flags:[flags.size,[...flags],iterated,cases.map(k=>flags.has(k)),flags instanceof Set,
      Object.isFrozen(flags),flags.keys===flags.values,flags.values===flags[Symbol.iterator]],
    main:[main===require.main,main.id,main instanceof mod,main.filename===process.argv[1],
      main.require("node:process")===process,mod.createRequire(main.filename).main===main,Array.isArray(main.paths)],
    loaded:["process","module","events","buffer"].map(k=>process.moduleLoadList.includes("NativeModule "+k)),
    config:[readonly,Object.isFrozen(config),Object.isFrozen(config.variables),config.variables.target_arch===process.arch],
    lifecycle:[],
  };
  const f=process.finalization;
  const held={};
  const record=(v,k)=>report.lifecycle.push([v===held,k]);
  const removed={};
  f.register(removed,record);
  f.registerBeforeExit(removed,record);
  f.unregister(removed);
  const cancel=f.register(held,record);
  cancel();cancel();
  f.register(held,record);
  f.registerBeforeExit(held,record);
  for(const invalid of [undefined,null,[],3,"s"]) {
    try{ f.register(invalid,record); }catch(e){ report.lifecycle.push([e.code,e.message]); }
  }
  process.on("exit",()=>{
    report.main.push(main.loaded);
    const payload=JSON.stringify(report);
    if(typeof cavettoEmit==="function") {
      const text=JSON.stringify({status:"PASS",payload});
      cavettoEmit(JSON.stringify([["text",2,text]]));
    } else console.log(payload);
  });
`;
try {
  const fixtures=["close","before-exit","unregister","unregister-function"];
  for(const name of fixtures) {
    const file=resolve(checkout,"test/fixtures/process",name+".mjs");
    run(process.execPath,[file]);
    await build({...config.base,outfile,plugins:[config.app],stdin:{resolveDir:here,
      contents:"require("+JSON.stringify(file)+");"+driver}});
    native();
  }
  writeFileSync(outfile,probe);
  const ref=JSON.parse(run(process.execPath,[outfile]));
  // Keep require.main and the directive prologue in the actual entry scope.
  await build({...config.base,outfile,plugins:[config.app],banner:{js:probe},stdin:{resolveDir:here,contents:handoff}});
  const actual=JSON.parse(native());
  assert.deepEqual(actual,ref);
  assert.deepEqual(actual.lifecycle.slice(-2),[[true,"beforeExit"],[true,"exit"]]);
  if (process.platform === "linux") {
    // Keep output pending until the host revokes this specific re-entry grant.
    writeFileSync(outfile, String.raw`
      const emit = value => cavettoEmit(JSON.stringify([["text", 2, JSON.stringify(value)]]));
      cavettoEmit(JSON.stringify([["create", 1, "fragment", "", ""],
        ["create", 2, "text", "", "pending"], ["insert", 1, 2, null]]));
      if (process.argv[2] === "child") {
        process.getBuiltinModule("fs").writeSync(1, Buffer.from("private"));
        setTimeout(() => emit({status: "PASS"}), 2400);
      } else {
        const {execFile} = process.getBuiltinModule("child_process");
        let spawned = false;
        const child = execFile(process.execPath, ["/app/entry.cjs", "child"], (error, out) => {
          emit({status: "PASS", payload: {spawned, code: error?.code, bytes: out?.length ?? 0}});
        });
        child.once("spawn", () => {
          spawned = Number.isSafeInteger(child.pid) && child.pid > 0;
          emit({status: "PROCESS_REVOKE"});
        });
      }
    `);
    assert.deepEqual(native(true), {spawned: true, code: "EACCES", bytes: 0});
  }
  console.log(JSON.stringify({status:"PASS",fixtures,flags:ref.flags[1].length,lookups:ref.flags[3].length,main:actual.main,config:actual.config}));
} finally {rmSync(dir,{recursive:true,force:true});}
