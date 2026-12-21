// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {build} from "esbuild";
import config from "./build.cjs";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-esm-"));
const probe = join(dir,"entry.mjs");
const outfile = join(dir,"entry.bundle.mjs");
const script = String.raw`import assert from "node:assert/strict";
import path, {join as joinPath, sep} from "node:path";
import {join as bareJoin} from "path";
import * as pathNs from "node:path";
import {syncBuiltinESMExports} from "node:module";
import {createRequire} from "node:module";

const require = createRequire(import.meta.url);
const cjs = require("node:path");
const report = value => {
  const json = JSON.stringify({status:"PASS",payload:JSON.stringify(value)});
  if (typeof cavettoEmit === "function") {
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
  } else console.log("result="+json);
};
try {
  const state = {};
  state.defaultIdentity = path === cjs;
  state.namedIdentity = joinPath === cjs.join;
  state.namespaceDefault = pathNs.default === cjs;
  state.namespaceNamed = pathNs.join === cjs.join;
  state.sep = sep === cjs.sep;
  state.alias = joinPath === path.join;
  state.bareBefore = bareJoin("a","b");
  state.before = joinPath("a","b");
  const original = cjs.join;
  cjs.join = (...parts) => "mutated:" + parts.join("/");
  state.beforeRefresh = joinPath("a","b");
  syncBuiltinESMExports();
  state.afterRefresh = joinPath("a","b");
  state.bareAfter = bareJoin("a","b");
  state.namespaceAfter = pathNs.join("a","b");
  state.defaultAfter = path.join("a","b");
  syncBuiltinESMExports();
  state.idempotent = joinPath("a","b");
  delete cjs.join;
  syncBuiltinESMExports();
  state.deleted = typeof joinPath;
  state.bareDeleted = typeof bareJoin;
  cjs.join = original;
  syncBuiltinESMExports();
  state.restored = joinPath("a","b");
  state.bareRestored = bareJoin("a","b");
  cjs.addedProperty = 1;
  syncBuiltinESMExports();
  state.added = Object.hasOwn(pathNs, "addedProperty");
  delete cjs.addedProperty;
  syncBuiltinESMExports();
  state.addedDeleted = Object.hasOwn(pathNs, "addedProperty");
  state.invalid = [];
  try { syncBuiltinESMExports(1); } catch (error) { state.invalid.push(error.name); }
  report(state);
} catch (error) {
  report({status:"FAIL",message:String(error),stack:error.stack});
}`;
function run(cmd:string,args:string[],cwd:string) {
  const r = spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && line, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(line) as {status:string,payload:string};
  assert.equal(packet.status,"PASS",line.slice(0,600));
  const state=JSON.parse(packet.payload);
  assert.notEqual(state.status,"FAIL",state.message);
  return state;
}
try {
  writeFileSync(probe,script);
  await build({...config.base,entryPoints:[probe],outfile,plugins:[config.app],
    define:{"import.meta.url":JSON.stringify("file:///app/entry.mjs")}});
  const ref = run(process.execPath,[probe],dir);
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),outfile,join(dir,"app")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
} finally { rmSync(dir,{recursive:true,force:true}); }
