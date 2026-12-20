// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-module-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`{ const mapped = new Error();
  const report = value => {
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  try {
    const m = process.getBuiltinModule("module");
    const fs = process.getBuiltinModule("fs");
    const {join} = process.getBuiltinModule("path");
    const url = process.getBuiltinModule("url");
    const entry = process.argv[1];
    const root = process.cwd();
    const base = join(root, "project/lib/entry.js");
    const save = (name,text="")=> {
      const path = join(root, name);
      fs.mkdirSync(join(path,".."), {recursive:true});
      fs.writeFileSync(path,text);
    };
    const settings = ()=>{
      const s = m.getSourceMapsSupport();
      return [process.sourceMapsEnabled,Object.getPrototypeOf(s) === null,Object.isFrozen(s),s];
    };
    const initial = settings();
    const map = m.findSourceMap(entry);
    const frame = mapped.stack.includes("source.ts:3:5");
    const file = url.pathToFileURL(entry);
    const direct = [map instanceof m.SourceMap, m.findSourceMap(file.href)===map,
      m.findSourceMap(file)===undefined,m.findSourceMap("node:module")===undefined,
      map?.findEntry(0,0).originalSource.endsWith("/src/source.ts"),map?.lineLengths];
    const states = [];
    process.setSourceMapsEnabled(false);
    states.push(settings(),m.findSourceMap(entry)===map);
    m.setSourceMapsSupport(true);
    states.push(settings());
    m.setSourceMapsSupport(false,{nodeModules:true});
    states.push(settings());
    const failed = callback => {try {callback();} catch (e) {return [e.name,e.code,e.message];}};
    states.push(failed(()=>m.setSourceMapsSupport(true,{generatedCode:3})),settings());
    process.setSourceMapsEnabled(true);
    states.push(settings());
    save("orphan.js");
    save("project/package.json",'{"name":"me","exports":"./lib/entry.js"}');
    save("project/lib/entry.js");
    save("project/lib/a #.js");
    save("project/node_modules/pkg/package.json","{}");
    save("project/node_modules/pkg/sub/package.json","{}");
    save("project/node_modules/pkg/sub/index.js");
    save("project/node_modules/@scope/name/package.json","{}");
    save("project/bad/package.json","{");
    save("project/bad/index.js");
    const resolve = (...args)=>{
      try {
        const result = m.findPackageJSON(...args);
        return result?.slice(join(root,"/").length);
      } catch(e) {return e.code;}
    };
    const parent = url.pathToFileURL(base);
    const files = [
      resolve(),resolve("pkg",null),resolve(Symbol(),base),resolve("foo","./entry.cjs"),
      resolve("./entry.js",base),resolve("./entry.js",String(parent)),resolve(new URL("./entry.js",parent)),
      resolve("./a%20%23.js",parent),resolve("./a%2Fentry.js",base),
      resolve("me/lib",base),resolve("pkg/sub",base),resolve("@scope/name/file",parent),
      resolve("../node_modules/pkg/sub/index.js",parent),resolve("../node_modules/pkg/sub",parent),
      resolve("../node_modules/pkg/sub/",parent),resolve("../bad/index.js",base),
      resolve("missing",base),resolve("./missing",base),resolve("./x"),resolve("node:fs"),
      resolve("../../orphan.js",parent),resolve("pkg",url.pathToFileURL(join(root,"project/"))),
    ];
    const first = m.createRequire("file:///app/node_modules/pkg/lib/index.js");
    const second = m.createRequire("/other/file.cjs");
    const lookup = first.resolve.paths;
    const paths = [second.resolve.paths("./x"),new m.Module("x").isPreloading,lookup("./x"),lookup("node:fs"),
      lookup("pkg").slice(0,4),failed(()=>lookup(2))];
    report({status:"PASS",initial,frame,direct,states,files,paths});
  } catch(error) { report({status:"FAIL",message:String(error),stack:error.stack}); }
}`;
const data = JSON.stringify({version:3,sourceRoot:"src/",sources:["source.ts"],names:[],mappings:"AAEI"});
type Packet = {status:string; frame:boolean; initial:unknown[]; files:string[]};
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
    assert.equal(ref.frame,enabled);
    assert.equal(ref.files[10],"project/node_modules/pkg/package.json");
    const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],enabled);
    assert.deepEqual(actual,ref);
    console.log(JSON.stringify({status:actual.status,enabled,paths:actual.files.length}));
  }
} finally { rmSync(dir,{recursive:true,force:true}); }
