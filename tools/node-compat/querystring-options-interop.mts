// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-querystring-options-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const qs=process.getBuiltinModule('querystring');
const pairs=[];
for (const method of ['parse', 'decode', 'encode', 'stringify']) {
  const parsing = method === 'parse' || method === 'decode';
  for (const label of ['default', 'custom codec', 'callable with codec',
                       'maxKeys changing getter', 'maxKeys zero', 'maxKeys one', 'throwing getter',
                       'custom delimiters', 'inherited property codec', 'empty input', 'null input', 'shrink with codec', 'separator coercion',
                       'codec changes', 'numeric encoder', 'limit coercion']) {
    const calls = [];
    const list = ['one', 'two', 'three'];
    let input = parsing ? 'a=1&b=2&c=x+y' : {a: list, b: 'two'};
    let sep = '&', eq = '=';
    let target = {};
    const property = parsing ? 'decodeURIComponent' : 'encodeURIComponent';
    function codec(s) { calls.push(['codec', s]); if (label === 'shrink with codec' && s === 'one') list.length = 1; return '[' + s + ']'; }
    switch (label) {
      case 'custom codec': target[property] = codec; break;
      case 'callable with codec': target = function() {}; target[property] = codec; break;
      case 'maxKeys changing getter': {
        let reads = 0;
        Object.defineProperty(target, 'maxKeys', {get(){return ++reads === 4 ? 2 : 1;}});
        break;
      }
      case 'maxKeys zero': target.maxKeys = 0; break;
      case 'maxKeys one': target.maxKeys = 1; break;
      case 'throwing getter': Object.defineProperty(target, property, {get(){calls.push(['get', property]); throw new TypeError('boom');}}); break;
      case 'custom delimiters': sep = ';'; eq = ':'; input = parsing ? 'a:1;b:2;c:x+y' : {a: list, b: 'two'}; target[property] = codec; break;
      case 'inherited property codec': Object.setPrototypeOf(target, {[property]: codec}); break;
      case 'empty input': input = parsing ? '' : {}; break;
      case 'null input': input = null; break;
      case 'shrink with codec': target[property] = codec; break;
      case 'codec changes': {
        let reads = 0;
        Object.defineProperty(target, property, {get(){return ++reads === 1 ? s => 'first' : codec;}});
        break;
      }
      case 'numeric encoder': eq = 3; target[property] = () => 2; break;
      case 'limit coercion': {
        let reads = 0;
        const limit = {valueOf(){calls.push(['limit']); return 1;}};
        Object.defineProperty(target, 'maxKeys', {get(){return ++reads === 4 ? limit : 1;}});
        break;
      }
      case 'separator coercion': sep = {toString(){calls.push(['get', 'sep']); return '&';}}; target[property] = codec; break;
    }
    const options = new Proxy(target, {get(t, k) { calls.push(['get', String(k)]); return t[k]; }});
    let result;
    try { result = qs[method](input, sep, eq, options); } catch (e) { result = {error: e.name}; }
    pairs.push([method, label, result, calls]);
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
  assert.equal(ref.length,64);
  assert.equal(actual.length,64);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:actual.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
