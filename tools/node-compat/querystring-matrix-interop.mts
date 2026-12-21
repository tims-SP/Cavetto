// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-querystring-matrix-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const qs=process.getBuiltinModule('querystring');
const cases=['ab','aa','a','ab+','b+','+','é','🎨','+a','a+','&','%20','a=b',':=','||','::'];
const base=['a','b','+','aa','%','%20','a=b','🎨','ab+','||',':',''];
const pairs=[];
for(const s of cases)for(const e of cases)for(const b of base.concat([s,e])){
  for(const x of [b+s+e+'a',b+e+b+s+b,'a'+e+b+'+c'+s+b,b+s[0]+e+s+b,'k'+e+s+b+'='+b]){
    let v;try{v=qs.parse(x,s,e);}catch(err){v={name:err?.name??null,code:err?.code??null,message:String(err?.message??'')};}
    pairs.push(v);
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
  assert.equal(ref.length,17920);
  assert.equal(actual.length,17920);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:actual.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
