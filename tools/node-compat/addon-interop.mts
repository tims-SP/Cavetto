// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-addon-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const m=process.getBuiltinModule('module'),fs=process.getBuiltinModule('fs'),
  path=process.getBuiltinModule('path');
const root=process.cwd();
const files=path.join(root,'files');
const normalize=p=>typeof p==='string'?path.relative(root,p):p;
function observe(run){try{return {ok:run()}}catch(e){return {name:e.name,code:e.code,message:e.message.replace('- '+files,'- <root>/files')}}}
const state={};

const save=(name,text="")=>{const p=path.join(root,name);fs.mkdirSync(path.join(p,'..'),{recursive:true});fs.writeFileSync(p,text);return p};

state.dlopen=[typeof process.dlopen,process.dlopen.length,process.dlopen.name,Object.getOwnPropertyDescriptor(process,'dlopen')?.writable];

const bad=save('bad.node','not a module');
const missing=path.join(root,'missing.node');
const unreadable=save('blocked.node','x');

const moduleNone=observe(()=>process.dlopen(undefined,undefined));
const moduleNull=observe(()=>process.dlopen(null,{}));
const moduleNumber=observe(()=>process.dlopen(1,{}));
const moduleString=observe(()=>process.dlopen('x',{}));
const modulePlain=observe(()=>process.dlopen({},{}));
const moduleBad=observe(()=>{const mod={exports:{}};process.dlopen(mod,bad);return mod.exports;});
const moduleMissing=observe(()=>{const mod={exports:{}};process.dlopen(mod,missing);return mod.exports;});
const moduleNoArg=observe(()=>process.dlopen({exports:{}}));
const moduleUndef=observe(()=>{const mod={exports:{}};process.dlopen(mod,undefined);return mod.exports;});
const moduleBlocked=observe(()=>{const mod={exports:{}};process.dlopen(mod,unreadable);return mod.exports;});

let getterCalls=0;
const hostile={exports:{}};
Object.defineProperty(hostile,'exports',{get(){getterCalls++;throw new Error('getter boom');}});
const moduleGetter=observe(()=>process.dlopen(hostile,bad));
const noExports=observe(()=>process.dlopen(Object.create(null),bad));

const flags=[0,1,-1,2**31,Number.NaN,'1',null,undefined];
const flagResults=flags.map(flags=>observe(()=>{const mod={exports:{}};process.dlopen(mod,bad,flags);return mod.exports;}));

const hostilePath={toString(){throw new Error('path boom');}};
const hostilePathResult=observe(()=>process.dlopen({exports:{}},hostilePath));
const hostileFlags={valueOf(){throw new Error('flags boom');}};
const hostileFlagsResult=observe(()=>process.dlopen({exports:{}},bad,hostileFlags));

state.dlopenErrors={moduleNone,moduleNull,moduleNumber,moduleString,modulePlain,moduleBad,moduleMissing,
  moduleNoArg,moduleUndef,moduleBlocked,moduleGetter,noExports,flagResults,
  hostilePath:hostilePathResult,hostileFlags:hostileFlagsResult,getterCalls};

// All addon paths below live inside this app's storage.
save('files/addon.node','bad');
save('files/standalone/index.node','bad2');
save('files/intercepted.node','bad');
save('files/pkg/package.json','{"main":"./main.node"}');
save('files/pkg/main.node','bad3');
save('files/nested/package.json','{"main":"./inner"}');
save('files/nested/inner/index.node','nested');
save('files/fallback/package.json','{"main":"./inner"}');
save('files/fallback/inner/other.node','different');
save('files/fallback/index.node','fallback');
save('files/pkgjson/package.json','{"main":"./prefer.node"}');
save('files/pkgjson/prefer.node','bad4');
save('files/pkgjson/prefer.json','{"fromJson":true}');
save('files/ext.node','bad5');
save('files/ext.json','{"fromJson":false}');
save('files/exact.node','bad6');
save('files/dir/package.json','{"main":"./inner.node"}');
save('files/dir/inner.node','bad7');

const req=m.createRequire(path.join(files,'entry.cjs'));
const results={};
results.exact=observe(()=>req('./exact.node'));
results.implicitExtension=observe(()=>req('./ext'));
results.explicitJson=observe(()=>req('./ext.json'));
results.dirIndex=observe(()=>req('./standalone'));
results.auto=observe(()=>req('./addon'));
results.nested=observe(()=>req('./nested'));
results.fallback=observe(()=>req('./fallback'));
results.pkgMain=observe(()=>req('./pkg'));
results.pkgJsonPrecedence=observe(()=>req('./pkgjson'));
results.missing=observe(()=>req('./nothing'));
results.missingCached=req.cache[path.join(files,'nothing')]===undefined;
results.badCached=req.cache[path.join(files,'addon.node')]===undefined;
results.badAgain=observe(()=>req('./addon.node'));
results.dirIndexAgain=observe(()=>req('./dir'));

results.flagCache=observe(()=>req('./exact.node'));
results.resolved=normalize(req.resolve('./ext'));

save('files/retry.node','');
const retryPath=path.join(files,'retry.node');
results.retryReset=req.cache[retryPath]===undefined;
results.retryFirst=observe(()=>req('./retry.node'));
results.retrySecond=observe(()=>req('./retry.node'));
save('files/retry2.node','');
const retry2=path.join(files,'retry2.node');
fs.writeFileSync(retry2,'');
results.beforeRewrite=observe(()=>req('./retry2.node'));
fs.writeFileSync(retry2,'changed');
results.retryCache=req.cache[retry2]===undefined;

const original=process.dlopen;
const calls=[];
function replacement(mod,filename,...rest){
  calls.push([normalize(filename),arguments.length,mod&&typeof mod==='object',ref===mod]);
  mod.exports={replaced:true,filename:normalize(filename),rest:rest.length};
}
const ref={exports:{}};
process.dlopen=replacement;
let hookFirst,hookSecond;
try{
  hookFirst=observe(()=>req('./intercepted.node'));
  hookSecond=observe(()=>req('./intercepted.node'));
}finally{process.dlopen=original;}
state.results=results;
state.hook={calls:calls.slice(),first:hookFirst,second:hookSecond,identity:hookFirst.ok===hookSecond.ok};

process.dlopen=replacement;
const direct=observe(()=>{const mod={exports:{}};const extra=[1,2];
  process.dlopen(mod,path.join(root,'files','direct.node'),extra);return mod.exports;});
process.dlopen=original;
state.directHook=direct;
state.restored=process.dlopen===original;


const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string, args:string[], extraArgs:string[] = []) {
  const r = spawnSync(cmd,[...extraArgs,...args],{cwd:dir,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1600));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  writeFileSync(probe,script);
  const referenceModes=[["--no-addons"], ["--permission","--allow-fs-read="+dir,"--allow-fs-write="+dir]];
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  for (const mode of referenceModes) {
    const ref=run(process.execPath,[probe],mode);
    assert.deepEqual(ref.dlopen,["function",0,"dlopen",true]);
    assert.equal(ref.dlopenErrors.getterCalls,0);
    assert.equal(ref.dlopenErrors.moduleMissing.code,"ERR_DLOPEN_DISABLED");
    for(const key of ["auto","exact","nested","fallback","pkgMain","pkgJsonPrecedence","dirIndex","retryFirst","retrySecond"])
      assert.equal(ref.results[key].code,"ERR_DLOPEN_DISABLED");
    assert.equal(ref.results.missing.code,"MODULE_NOT_FOUND");
    assert.equal(ref.results.retryCache,true);
    assert.equal(ref.results.resolved,"files/ext.json");
    assert.equal(ref.hook.first.ok.replaced,true);
    assert.equal(ref.hook.calls.length,1);
    assert.equal(ref.hook.identity,true);
    assert.deepEqual(actual,ref);
  }
  console.log(JSON.stringify({status:"PASS",modes:referenceModes.length,errors:Object.keys(actual.dlopenErrors).length}));
} finally { rmSync(dir,{recursive:true,force:true}); }
