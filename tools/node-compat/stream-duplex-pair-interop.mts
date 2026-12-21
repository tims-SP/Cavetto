// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-stream-duplex-"));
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
  const {Readable,Writable,Duplex}=require("stream");
  const state={pairs:[],wrapper:{},normal:{},abort:{},autoDestroy:{}};
  const tick=()=>new Promise(resolve=>setImmediate(resolve));
  const settle=async()=>{await tick();await tick();await tick();};

  function makeReadable(){
    return new Readable({read(){}});
  }
  function makeWritable(){
    return new Writable({write(chunk,encoding,callback){callback();}});
  }

  async function pairCase(label,rDestroy,wDestroy){
      const r=makeReadable();
      const w=makeWritable();
      const d=Duplex.from({readable:r,writable:w});
      const events=[];
      const ids={r:new Error("r-"+label),w:new Error("w-"+label)};
      for(const name of ["error","close","end","finish"]){
        d.on(name,(err)=>{events.push([name,err===undefined?"none":String(err.message)]);});
        r.on(name,(err)=>{events.push(["r:"+name,err===undefined?"none":String(err.message)]);});
        w.on(name,(err)=>{events.push(["w:"+name,err===undefined?"none":String(err.message)]);});
      }
      if(rDestroy==="error")r.destroy(ids.r);
      if(rDestroy==="noarg")r.destroy();
      if(wDestroy==="error")w.destroy(ids.w);
      if(wDestroy==="noarg")w.destroy();
      await settle();
      return {label,events,rDestroyed:r.destroyed,wDestroyed:w.destroyed,dDestroyed:d.destroyed,errorIdentitySame:d.errored===ids.r||d.errored===ids.w,lastError:d.errored?String(d.errored.message):null};
  }

  state.pairs.push(await pairCase("r-error","error",null));
  state.pairs.push(await pairCase("w-error",null,"error"));
  state.pairs.push(await pairCase("r-destroy-noarg","noarg",null));
  state.pairs.push(await pairCase("w-destroy-noarg",null,"noarg"));

  // Explicit wrapper destroy with error
  {
    const r=makeReadable();
    const w=makeWritable();
    const d=Duplex.from({readable:r,writable:w});
    const events=[];
    const err=new Error("wrapper-boom");
    d.on("error",e=>events.push(["d:error",e===err?"same":String(e.message)]));
    d.on("close",()=>events.push(["d:close"]));
    r.on("error",e=>events.push(["r:error",e===err?"same":String(e.message)]));
    w.on("error",e=>events.push(["w:error",e===err?"same":String(e.message)]));
    r.on("close",()=>events.push(["r:close"]));
    w.on("close",()=>events.push(["w:close"]));
    d.destroy(err);
    await settle();
    state.wrapper={events,destroyed:d.destroyed,erroredSame:d.errored===err,rDestroyed:r.destroyed,wDestroyed:w.destroyed};
  }

  // Normal end/finish both sides
  {
    const r=new Readable({read(){this.push("hello");this.push(null);}});
    let collected="";
    const w=new Writable({write(chunk,encoding,callback){collected+=chunk.toString();callback();}});
    const d=Duplex.from({readable:r,writable:w});
    const events=[];
    d.on("data",chunk=>events.push(["d:data",chunk.toString()]));
    d.on("end",()=>events.push(["d:end"]));
    d.on("finish",()=>events.push(["d:finish"]));
    d.on("close",()=>events.push(["d:close"]));
    r.on("end",()=>events.push(["r:end"]));
    r.on("close",()=>events.push(["r:close"]));
    w.on("finish",()=>events.push(["w:finish"]));
    w.on("close",()=>events.push(["w:close"]));
    d.end("world");
    await settle();
    state.normal={events,collected,dReadable:d.readable,dWritable:d.writable,dDestroyed:d.destroyed};
  }

  // Standalone duplex abort signal
  {
    const controller=new AbortController();
    const d=new Duplex({read(){},write(chunk,encoding,callback){callback();},signal:controller.signal});
    const events=[];
    let errorCount=0;
    d.on("error",e=>{errorCount++;events.push(["error",e.name]);});
    d.on("close",()=>events.push(["close"]));
    controller.abort();
    await settle();
    state.abort={events,errorCount,destroyed:d.destroyed,erroredName:d.errored?d.errored.name:null};
  }

  // Standalone autoDestroy
  {
    const d=new Duplex({read(){this.push(null);},write(chunk,encoding,callback){callback();},autoDestroy:true});
    const events=[];
    d.on("end",()=>events.push(["end"]));
    d.on("close",()=>events.push(["close"]));
    d.resume();
    d.end();
    await settle();
    state.autoDestroy={events,destroyed:d.destroyed,readable:d.readable,writable:d.writable};
  }

  state.disposal=[];
  for(const kind of [Readable,Writable,Duplex]){
    for(const mode of ["active","normal","error","deferred","preError","preClose"]){
      const sentinel=new Error("sentinel");
      const s=new kind({
        read(){this.push(null);},write(c,e,cb){cb();},
        destroy(err,cb){
          if(mode==="deferred")setImmediate(cb,sentinel);
          else cb(mode==="error"?sentinel:err);
        },
      });
      const events=[];
      s.on("error",e=>events.push(["error",e.name,e.code,e===sentinel]));
      s.on("close",()=>events.push(["close"]));
      if(mode==="normal"){
        if(s.readable)s.resume();
        if(s.writable)s.end();
        await settle();
      }
      if(mode==="preError")s.destroy(sentinel);
      if(mode==="preClose")s.destroy();
      try{await s[Symbol.asyncDispose]();events.push(["resolved"]);}
      catch(e){events.push(["rejected",e===sentinel,e.code]);}
      await settle();
      state.disposal.push({mode,events,destroyed:s.destroyed});
    }
  }
  const corked=new Duplex({read(){},write(c,e,cb){cb();}});
  state.corked=[];
  corked.cork();
  corked.write("xyz",err=>state.corked.push(err?.code));
  corked.destroy();
  await settle();
  emit(state);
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
  assert.equal(ref.pairs.length,4);
  assert.deepEqual(ref.corked,["ERR_STREAM_DESTROYED"]);
  assert.equal(ref.disposal.length,18);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:27}));
}finally{rmSync(dir,{recursive:true,force:true})}
