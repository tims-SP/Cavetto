// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-path-arguments-"));
const probe=join(dir,"entry.cjs");
const script=`'use strict';
const path=process.getBuiltinModule('path');
const payload = (() => {
  const bad = [true, false, 7, null, {}, void 0, [], NaN];
  const invalid = [];
  function check(label, fn, ...args) {
    try {
      fn(...args);
    } catch (e) {
      const err = e;
      invalid.push([
        label,
        args.map((a) => typeof a === "number" && Number.isNaN(a) ? "NaN" : String(a)).join(" | "),
        { name: String(err.name), code: String(err.code), message: String(err.message) }
      ]);
    }
  }
  for (const ns of ["posix", "win32"]) {
    const p = path[ns];
    for (const t of bad) {
      check(\`\${ns}.join\`, p.join, t);
      check(\`\${ns}.resolve\`, p.resolve, t);
      check(\`\${ns}.normalize\`, p.normalize, t);
      check(\`\${ns}.isAbsolute\`, p.isAbsolute, t);
      check(\`\${ns}.relative\`, p.relative, t, "foo");
      check(\`\${ns}.relative\`, p.relative, "foo", t);
      check(\`\${ns}.parse\`, p.parse, t);
      check(\`\${ns}.dirname\`, p.dirname, t);
      check(\`\${ns}.basename\`, p.basename, t);
      check(\`\${ns}.extname\`, p.extname, t);
      if (t !== void 0) check(\`\${ns}.basename-suffix\`, p.basename, "foo", t);
    }
  }
  const valid = [path.posix.resolve(null, "/abs"), path.win32.resolve(null, "C:/abs")];
  for (const api of [path.posix, path.win32]) {
    valid.push(api.join("a", "b", "..", "c"), api.relative("/a/b", "/a/c"), api.basename("a.txt", ".txt"));
  }
  // The reference process and the application have different mount roots.
  // Feed both the same two directory snapshots without accessing host files.
  const originalCwd = process.cwd;
  try {
    for (const dir of ["/library/notes", "/export/tmp"]) {
      process.cwd = () => dir;
      valid.push(path.win32.resolve("D:/base", "C:foo"),
        path.win32.resolve("//host/share/root", "C:foo"),
        path.win32.resolve("c:/base", "D:/other", "C:foo"));
      for (const api of [path.posix, path.win32]) {
        valid.push(api.resolve(), api.resolve("book", "first.txt"),
          api.resolve("..", "shared"), api.relative("book", "/archive/entry"));
      }
    }
    process.cwd = () => { throw new Error("unexpected cwd lookup"); };
    valid.push(path.resolve("/fixed"), path.win32.resolve("C:/fixed"),
      path.win32.resolve(null, "C:book", "/fixed"), path.win32.resolve("/fixed", "C:book"));
  } finally {
    process.cwd = originalCwd;
  }
  return { invalid, valid };
})();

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
  console.log(JSON.stringify({status:"PASS",invalid:ref.invalid.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
