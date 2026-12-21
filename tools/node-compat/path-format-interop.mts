// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-path-format-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const path = process.getBuiltinModule("path");
const pairs = [];

for (const [apiName, api] of [["posix", path.posix], ["win32", path.win32]]) {
  const formatted = api.format;
  const base = "file";
  const baseProto = { name: "inherited" };

  const cases = [
    ["empty", () => ({})],
    ["leading-dot", () => ({ name: ".hidden", ext: ".txt" })],
    ["no-dot", () => ({ name: "readme", ext: "md" })],
    ["truthy-base-hides-throwing-name", () => ({
      base: "root",
      get name() {
        throw new TypeError("name");
      },
      ext: ".js"
    })],
    ["inherited-properties", () => Object.assign(Object.create(baseProto), { ext: ".js" })],
    ["throwing-getter", () => ({
      get name() {
        throw new Error("boom");
      },
      ext: ".js"
    })],
    ["root-equals-dir", () => ({ root: "/", dir: "/", base, ext: ".js" })],
    ["numeric-base-no-dir", () => ({ base: 42, ext: ".js" })],
    ["numeric-base-with-dir", () => ({ dir: "sub", base: 42, ext: ".js" })],
    ["ext-get-0", () => ({
      name: "mod",
      ext: {
        get 0() {
          throw new RangeError("zero");
        }
      }
    })],
    ["ext-to-primitive", log => {
      function Ext() {}
      Ext.prototype[Symbol.toPrimitive] = function (hint) {
        log.push(hint);
        return hint === "string" ? ".js" : 7;
      };
      return { name: "mod", ext: new Ext() };
    }],
    ["name-to-primitive", log => {
      function Name() {}
      Name.prototype[Symbol.toPrimitive] = function (hint) {
        log.push(hint);
        return hint === "string" ? "mod" : 8;
      };
      return { name: new Name(), ext: ".js" };
    }],
    ["dir-to-primitive", log => {
      function Dir() {}
      Dir.prototype[Symbol.toPrimitive] = function (hint) {
        log.push(hint);
        return hint === "string" ? "sub" : 9;
      };
      return { dir: new Dir(), name: "mod", ext: ".js" };
    }],
    ["falsey-ext", () => ({ name: "mod", ext: "" })]
  ];

  for (const [label, makeTarget] of cases) {
    const log = [];
    const target = makeTarget(log);
    let result;
    const proxy = new Proxy(target, {
      get(t, k) {
        log.push(String(k));
        return t[k];
      }
    });
    try {
      result = formatted(proxy);
    } catch (error) {
      result = error.name;
    }
    pairs.push([apiName + ":" + label, result, log]);
  }
}

const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(pairs)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);
`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:30000,maxBuffer:8*1024*1024,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{[^\r\n]*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.equal(ref.length,28);
  assert.equal(actual.length,28);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:actual.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
