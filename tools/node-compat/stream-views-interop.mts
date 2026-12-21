// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-stream-views-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
function emit(state){
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
}

async function run(){
  const pairs=[];
  const {Readable,Writable}=require("stream");
  const constructors=[Uint8Array,Uint16Array,Int32Array,Float32Array,DataView,BigUint64Array];
  const buf=new ArrayBuffer(32);
  const u8=new Uint8Array(buf);
  for(let i=0;i<32;i++)u8[i]=i;
  const toBytes = v => Array.from(new Uint8Array(v.buffer, v.byteOffset, v.byteLength));
  const drain=async(r)=>{const out=[];for await(const c of r)out.push(toBytes(c));return out;};
  for(const Ctor of constructors){
    const name=Ctor.name;
    const view=new Ctor(buf,8,2);
    const r1=new Readable({read(){}});
    r1.push(view);
    r1.push(null);
    const res1=await drain(r1);
    pairs.push([name,'readable.push',res1]);
    const r2=new Readable({read(){}});
    r2.unshift(view);
    r2.push(null);
    const res2=await drain(r2);
    pairs.push([name,'readable.unshift',res2]);
    const rec=[];
    const w1=new Writable({write(chunk,encoding,cb){rec.push({bytes:toBytes(chunk),encoding:encoding});cb();}});
    await new Promise((resolve,reject)=>{w1.on('finish',resolve);w1.on('error',reject);w1.write(view);w1.end();});
    pairs.push([name,'writable.write',rec]);
    const rec2=[];
    const w2=new Writable({objectMode:true,write(chunk,encoding,cb){rec2.push({identity:chunk===view,encoding:encoding});cb();}});
    await new Promise((resolve,reject)=>{w2.on('finish',resolve);w2.on('error',reject);w2.write(view);w2.end();});
    pairs.push([name,'writable.objectMode',rec2]);
  }
  for(const [enc,val] of [['buffer','hello'],['nonsense','hello'],['utf8','hello']]){
    let r={};
    try{
      const rec=[];
      const w=new Writable({write(chunk,encoding,cb){rec.push({bytes:toBytes(chunk),encoding:encoding});cb();}});
      await new Promise((resolve,reject)=>{w.on('finish',resolve);w.on('error',reject);w.write(val,enc);w.end();});
      r={bytes:rec[0].bytes,encoding:rec[0].encoding,errCode:null};
    }catch(e){
      r={errCode:e&&e.code!==undefined?e.code:null};
    }
    pairs.push(['Writable',enc,r]);
  }
  for (const delayed of [false, true]) {
    const order = [];
    const w = new Writable({
      write(chunk, encoding, cb) {
        order.push("write");
        if (delayed) setImmediate(cb);
        else cb();
      }
    });
    const done = new Promise(resolve => w.once("finish", () => { order.push("finish"); resolve(); }));
    w.end("x", function(err) { order.push(["end", arguments.length, err === null]); });
    await done;
    pairs.push({delayed, order});
  }
  emit({pairs});
}
run().catch(err=>emit({error:String(err)}));`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1"}});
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
  assert.ok(!ref.error && !actual.error, JSON.stringify([ref.error,actual.error]));
  assert.equal(ref.pairs.length,29);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:29}));
}finally{rmSync(dir,{recursive:true,force:true})}
