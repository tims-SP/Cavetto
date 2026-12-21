// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-buffer-fill-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const Buffer=process.getBuiltinModule('buffer').Buffer;

function run(){
  const cases = [
    [],
    [0],
    [255],
    ['00'],
    ['0'],
    ['0f'],
    ['f'],
    ['ff', 0],
    [1, 0],
    [1, 2],
    [1, 2, 5],
    [1, 2, 9],
    [1, 8, 999],
    [1, -1],
    [1, -2],
    [1, -1, -1],
    [1, -5, -2],
    [1, 2, -1],
    [1, 2, -5],
    [1, -10, 3],
    [1, -10, -5],
    [1, 5, 2],
    [1, 0, 0],
    [1, -1, -1],
    [1, 1, 1],
    ['abc', 'utf8'],
    ['abc', 'utf8', 1],
    ['abc', 'utf8', 1, 4],
    ['abc', 0],
    ['abc', 1, 2],
    ['abc', 'utf8', '1'],
    ['abc', null],
    ['abc', undefined, 1], ['abc', undefined, 1, 'hex'], [1, undefined, 2],
    ['abc', 'hex'],
    ['6162', 'hex'],
    ['616', 'hex'],
    ['zz', 'hex'],
    ['abc', 'base64'],
    ['YWJj', 'base64'],
    ['é', 'utf8'],
    ['é', 'latin1'],
    ['é', 'ucs2'],
    ['é', 'utf16le'],
    ['é', 'utf16le', 0, 2],
    [1, NaN],
    [1, 2, NaN],
    [1, undefined],
    [1, 2, undefined],
    [1, null],
    [1, '1'],
    [1, 1.5],
    [1, 2.5, 4.5],
    [1, -1.5],
    [1, 0, 0],
    [1, 0, -0],
    [1, -0, -0],
    [1, 2, true],
    [1, false, true],
    [1, {}],
    [1, 2, {}],
    [1, 999999999999999999999],
    [1, 1e30],
    [-1],
    [256],
    [1, 'abc'],
    [1, 0, 'abc'],
    [1, '0', '2'],
    ['abc', 'invalid-encoding'],
    ['abc', 'hex', 2],
    [1, 1, 2, 'utf8'],
    ['', 'utf8', 0, 8],
    ['', 'hex', 0, 8],
    [0, 0, 0, 0],
    [255, -3, 6],
    [255, 3, -1],
    [1, 2, 3, 4],
    [1, -1, 2],
    [1, 2, 1],
    [1, 6, 8],
    ["a", 0, 0, false], ["a", 0, 0, "bad"], ["a", 0, 0, null], ["", 1, 4],
    [new Uint8Array()], [Buffer.alloc(0)], [new DataView(new Uint8Array([1,2,3]).buffer,1,2)],
    [new Uint16Array([258,772])], [NaN], [1.5], [null], [undefined], [{}]
  ];
  const trace = cases.map(args=>{
    const b=Buffer.from([0,1,2,3,4,5,6,7]);
    try{
      return [b.fill(...args)===b,b.toString("hex")];
    }catch(e){
      return [e.name,e.code,e.message];
    }
  });
  for(const [start,stop,offset] of [[1,4,0],[0,4,2],[2,7,1]]){
    const b=Buffer.from([0,1,2,3,4,5,6,7]);
    trace.push(b.fill(b.subarray(start,stop),offset).toString("hex"));
  }
  const shadowArgs = [
    [''],[42],['ab'],['ab',1,4],['a',6,6],[1,0,5],[1,4,5],[1,5,6],['a',6,3]
  ];
  for(const shadowView of [false,true]) for(const args of shadowArgs){
    const b=Buffer.from('test');
    const backing=new Uint8Array(b.buffer,b.byteOffset,b.byteLength);
    Object.defineProperty(b,'length',{value:8});
    const other=new ArrayBuffer(8);
    if(shadowView) Object.defineProperties(b,{
      byteOffset:{value:0},byteLength:{value:8},buffer:{value:other}
    });
    let result;
    try{result=b.fill(...args)===b}
    catch(e){result=[e.name,e.code,e.message]}
    trace.push([result,Array.from(backing),Array.from(new Uint8Array(other))]);
  }
  return trace;
}
const payload=run();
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
  assert.ok(ref.length>60);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
