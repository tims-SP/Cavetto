// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-buffer-search-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const Buffer=process.getBuiltinModule("buffer").Buffer;
const payload={rows:[]};
const buf=Buffer.from("abcdefabcdef");
const url=Buffer.from("ab\u00e9\u00e9ab","utf16le");
const needles=["ab",Buffer.from("bc"),Buffer.from([0xe9,0x00]),"",Buffer.from("")];
const refs=[buf,url];
for(const b of refs){
  for(const needle of needles){
  for(const offset of [0,-1,1.5,5,100])for(const end of [undefined,0,3,100]){
    let index,last,inc,error;
    try{index=b.indexOf(needle,offset,end);last=b.lastIndexOf(needle,offset,end);
      inc=b.includes(needle,offset,end);}catch(e){error=[e.name,e.code,e.message];}
    payload.rows.push([b.toString("latin1"),String(needle),offset,end,index,last,inc,error??null]);
  }
  }
  for(const enc of ["unknown","utf16le",null,"", "ucs-2"]){
    let out,error;
    try{out=[b.indexOf("ab",0,undefined,enc),b.lastIndexOf("ab",0,undefined,enc),
      b.includes("ab",0,undefined,enc)];}catch(e){error=[e.name,e.code,e.message];}
    payload.rows.push([b.toString("latin1"),enc,out??null,error??null]);
  }
  for(const bad of [null,undefined,true,{}]){
    let out,error;
    try{out=b.indexOf(bad);}catch(e){error=[e.name,e.code,e.message];}
    payload.rows.push([b.toString("latin1"),"bad",out??null,error??null]);
  }
}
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
  assert.equal(ref.rows.length,218);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",rows:ref.rows.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
