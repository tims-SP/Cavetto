// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {createRequire} from "node:module";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,symlinkSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable or --resolver-only");
const exported = [
  "config", "config/defaults", "config/private", "config/data/defaults.json", "config/blocked",
  "config/import-only", "config/escape", "config/missing", "config/no-extension", "config/first",
  "config/nested-dependency", "config/encoded", "config/package.json", "config/tunnel",
  "@demo/pkg", "@demo/pkg/nested", "broken-map", "conditions",
];
const dir = mkdtempSync(join(tmpdir(),"cavetto-resolution-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const m=process.getBuiltinModule('module'),fs=process.getBuiltinModule('fs'),path=process.getBuiltinModule('path');
const root=path.join(process.cwd(),"fixtures");
const state={};
function observe(run){try{return {ok:run()}}catch(e){return {name:e.name,code:e.code,message:e.message}}}
function save(name,text){const file=path.join(root,name);fs.mkdirSync(path.dirname(file),{recursive:true});fs.writeFileSync(file,text)}
function rel(value){return typeof value==='string'&&value.startsWith(root)?value.slice(root.length):value}
function relError(error){return error&&typeof error==='object'&&'message' in error?{...error,message:String(error.message).split(root).join('<root>')}:error}
function observeRel(run){const out=observe(run);return out.ok!==undefined?{ok:rel(out.ok)}:relError(out)}
// Fixtures live inside the application filesystem at runtime.
save('app/lib/entry.cjs','');
save('app/lib/data.json','{"v":1}');
save('app/lib/dir/index.json','{"v":2}');
save('app/lib/pkg/package.json','{"main":"lib/main"}');
save('app/lib/pkg/lib/main.json','{"v":3}');
save('app/lib/nested/package.json','{"main":"deep/entry.json"}');
save('app/lib/nested/deep/entry.json','{"v":4}');
save('app/lib/fallback/package.json','{"main":"missing"}');
save('app/lib/fallback/index.json','{"v":5}');
save('app/lib/broken/package.json','{');
save('app/lib/broken/index.json','{"v":6}');
save('app/lib/typed/package.json','{"main":42}');
save('app/lib/typed/index.json','{"v":7}');
save('app/node_modules/bare/package.json','{"main":"src/index"}');
save('app/node_modules/bare/src/index.json','{"v":8}');
save('app/node_modules/empty/package.json','{"main":""}');
save('app/node_modules/empty/index.json','{"v":9}');
save('app/node_modules/escape/package.json','{"main":"../outside"}');
save('app/node_modules/escape/index.json','{"v":10}');
save('app/outside.json','{"v":11}');
save('other/node_modules/bare/package.json','{"main":"alt"}');
save('other/node_modules/bare/alt.json','{"v":12}');
save('other/local.json','{"v":13}');
save('app/node_modules/config/package.json', JSON.stringify({main:'private.json',exports:{
  './defaults':'./data/defaults.json',
  './blocked':{require:null,default:'./private.json'},
  './import-only':{import:'./private.json'},
  './escape':'./../outside.json',
  './nested-dependency':'./node_modules/pkg/config.json',
  './encoded':'./%2E%2E/outside.json',
  './tunnel':'./missing/tunnel.json',
  './link':'./link.json',
  './runtime':'./runtime.cjs',
  './missing':'./missing.json',
  './no-extension':'./data/defaults',
  './first':{default:'./data/defaults.json',require:'./private.json'}
}}));
save('app/node_modules/config/data/defaults.json','{"v":14}');
save('app/node_modules/config/private.json','{"v":15}');
save('app/node_modules/config/blocked.json','{"v":16}');
save('app/node_modules/outside.json','{}');
save('app/node_modules/config/node_modules/pkg/config.json','{}');
save('node_modules/config/tunnel.json','{}');
save('app/node_modules/@demo/pkg/package.json',JSON.stringify({exports:{
  '.':'./root.json','./nested':{import:'./unused.json',node:{require:'./root.json'}}
}}));
save('app/node_modules/@demo/pkg/root.json','{"v":17}');
save('app/node_modules/broken-map/package.json','{"exports":{".":"./a.json","default":"./b.json"}}');
save('app/node_modules/conditions/package.json','{"exports":{"import":"./unused.json","require":"./ok.json"}}');
save('app/node_modules/conditions/ok.json','{"v":18}');
const req=m.createRequire(path.join(root,'app/lib/entry.cjs'));
const requests=${JSON.stringify(exported)};
state.exports=requests.map(id=>{
  try{const value=req(id);return [rel(req.resolve(id)),value]}catch(e){return e.code}
});
state.exportPaths=requests.map(id=>{
  try{return rel(req.resolve(id))}catch(e){return e.code}
});
state.exportCache=req('@demo/pkg')===req('@demo/pkg/nested');
state.relative=[rel(req.resolve('./data')),rel(req.resolve('./data.json')),rel(req.resolve('./dir')),rel(req.resolve('./pkg')),rel(req.resolve('./nested')),rel(req.resolve('./fallback')),rel(req.resolve('./typed'))];
state.bare=[rel(req.resolve('bare')),rel(req.resolve('empty')),rel(req.resolve('escape'))];
state.errors=[observeRel(()=>req.resolve('./broken')),observeRel(()=>req.resolve('./missing')),observeRel(()=>req.resolve('missing-package'))];
state.values=[req('./data'),req('./dir'),req('./pkg'),req('./nested'),req('./fallback'),req('./typed'),req('bare'),req('empty'),req('escape')];
state.cache=[req('./data')===req('./data.json'),req('./pkg')===req('./pkg/lib/main.json')];
// require.resolve(id, {paths}) uses the supplied roots only.
const roots=[path.join(root,'app/lib'),path.join(root,'other')];
state.paths=[rel(req.resolve('./data',{paths:roots})),rel(req.resolve('bare',{paths:roots})),rel(req.resolve('./local',{paths:[path.join(root,'other')]}))];
state.pathErrors=[observeRel(()=>req.resolve('./data',{paths:[]})),observeRel(()=>req.resolve('./data',{paths:'x'})),observeRel(()=>req.resolve('./data',{paths:[1]})),observeRel(()=>req.resolve('./data',{paths:['relative']})),observeRel(()=>req.resolve('./data',{paths:null})),observeRel(()=>req.resolve('./data',{paths:[path.join(root,'app/lib')]})),observeRel(()=>req.resolve('bare',{paths:[path.join(root,'app/lib')]}))];
// Bare requests with options still go through hooks and builtins.
state.pathBuiltin=[req.resolve('node:fs',{paths:roots}),req.resolve('fs',{paths:roots})];
state.pathsShape=[Array.isArray(req.resolve.paths('./data')),req.resolve.paths('node:fs'),req.resolve.paths('./data')[0]===path.join(root,'app/lib')];
// Hook order and cache identity across resolve/load.
delete req.cache[req.resolve('./data')];
const trace=[];
const hooks=m.registerHooks({
 resolve(spec,ctx,next){trace.push(['resolve',spec]);const out=next(spec,ctx);trace.push(['resolved',rel(out.url.replace(/^file:\/\//,''))]);return out},
 load(url,ctx,next){trace.push(['load',rel(url.replace(/^file:\/\//,''))]);const out=next(url,ctx);trace.push(['loaded',rel(url.replace(/^file:\/\//,''))]);return out}
});
const first=req('./data'),second=req('./data');
hooks.deregister();
state.hooks=[first,first===second,trace,req('./data')===first];
// A hook that redirects to another JSON file keeps the cache keyed by the
// resolved URL, so the original request and the target share one instance.
const redirect=m.registerHooks({resolve(spec,ctx,next){return spec==='alias'?{url:new URL('./data.json',ctx.parentURL).href,shortCircuit:true}:next(spec,ctx)}});
state.redirect=[req('alias')===req('./data'),req('alias')===req('./data.json')];
redirect.deregister();
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  if (executable === "--resolver-only") {
    // Exercise only the TypeScript resolver on Node, without implying a VM run.
    const {buildSync} = await import("esbuild");
    const outfile = join(dir, "resolver.cjs");
    buildSync({entryPoints:[join(import.meta.dirname,"module-json.ts")], outfile,
      platform:"node", format:"cjs", bundle:true});
    const {findModuleFile,parseJSON} = createRequire(import.meta.url)(outfile) as typeof import("./module-json.ts");
    const root = join(dir, "fixtures");
    const roots = ["app/lib/node_modules","app/node_modules","node_modules"].map(path => join(root,path));
    const results = exported.map(id => {
      try {
        const file = findModuleFile(id, roots);
        if (!file) return "MODULE_NOT_FOUND";
        return [file.slice(root.length), parseJSON(file, readFileSync(file,"utf8"))];
      } catch (error) {
        if (error instanceof Error && "code" in error) return error.code;
        throw error;
      }
    });
    assert.deepEqual(results, ref.exports);
    assert.deepEqual(results.map(item=>Array.isArray(item)?item[0]:item), ref.exportPaths);
    // Private filesystem checks with stricter behavior than the Node reference.
    const pkg = join(root, "app/node_modules/config");
    writeFileSync(join(pkg, "runtime.cjs"), "module.exports = 1");
    assert.throws(() => findModuleFile("config/runtime", roots), {code:"MODULE_NOT_FOUND"});
    if (process.platform !== "win32") {
      symlinkSync("../outside.json", join(pkg, "link.json"));
      assert.throws(() => findModuleFile("config/link", roots), {code:"ERR_INVALID_PACKAGE_TARGET"});
    }
    console.log("Node reference vs TypeScript resolver only:", results.length, "matches");
  } else {
    const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
    assert.deepEqual(actual,ref);
    console.log(JSON.stringify({status:"PASS",steps:actual.hooks[2].length,errors:actual.errors.length}));
  }
}finally{rmSync(dir,{recursive:true,force:true})}
