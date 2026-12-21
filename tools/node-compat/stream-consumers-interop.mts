// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-stream-consumers-"));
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
  const consumers=require("stream/consumers");
  const {ReadableStream}=require("stream/web");
  const {Readable}=require("stream");
  const {Buffer}=require("buffer");
  const state={methods:{},cases:{},lockedGetterCalls:0};
  const locked=new ReadableStream({start(){}});
  const reader=locked.getReader();
  const errInfo=err=>({name:String(err&&err.name),code:err&&err.code,message:String(err&&err.message)});
  const checkLock=async(fn)=>{
    try{
      const p=fn(locked);
      if(!(p&&typeof p.then==="function"))return {sync:true,message:"non-promise"};
      try{
        await p;
        return {sync:false,resolved:true};
      }catch(err){
        return {sync:false,rejected:errInfo(err)};
      }
    }catch(err){
      return {sync:true,threw:errInfo(err)};
    }
  };
  for(const key of ["blob","arrayBuffer","bytes","buffer","text","json"]){
    state.methods[key]=await checkLock(consumers[key]);
  }
  reader.releaseLock();
  const streamOf=(chunks)=>new ReadableStream({start(c){for(const x of chunks)c.enqueue(x);c.close();}});
  const runOne=async(label,fn)=>{
    try{state.cases[label]=await fn();}catch(err){state.cases[label]=Object.assign({threw:true},errInfo(err));}
  };
  await runOne("textInvalidObject",()=>consumers.text(streamOf([{}])));
  await runOne("jsonInvalidObject",()=>consumers.json(streamOf([{}])));
  await runOne("lockOptions",()=>{
    const web=streamOf(["x"]);
    const held=web.getReader(),results=[];
    const cause=new Error("options getter");
    for(const read of [()=>web.getReader({mode:"bad"}),()=>web.values(42),
      ()=>web.getReader({get mode(){throw cause;}}),()=>web.values({get preventCancel(){throw cause;}})]){
      try{read();results.push("unexpected success");}
      catch(e){results.push(e===cause?"same":errInfo(e));}
    }
    held.releaseLock();
    return results;
  });
  await runOne("releaseOnGet",async()=>{
    const web=streamOf(["x"]);
    const held=web.getReader();
    let calls=0;
    const next=web.getReader({get mode(){calls++;held.releaseLock();return undefined;}});
    const {value}=await next.read();
    next.releaseLock();
    return {value,calls};
  });
  await runOne("empty",()=>consumers.text(streamOf([])));
  await runOne("blobObjects",async()=>{
    const b=await consumers.blob(streamOf([{},{}]));
    return {size:b.size,type:b.type,bytes:Array.from(await b.bytes())};
  });
  await runOne("blobMixed",async()=>{
    const b=await consumers.blob(streamOf(["hello",new Uint8Array([1,2,3])]));
    return {size:b.size,type:b.type,bytes:Array.from(await b.bytes())};
  });
  await runOne("splitUtf8",()=>consumers.text(streamOf([new Uint8Array([0xe2,0x82]),new Uint8Array([0xac])])));
  await runOne("truncatedUtf8",()=>consumers.text(streamOf([new Uint8Array([0xe2,0x82])])));
  await runOne("mixedStrings",()=>consumers.text(streamOf(["ab",new Uint8Array([0x63]),"d"])));
  await runOne("validJson",()=>consumers.json(streamOf(["{\"a\":","1}"])));
  await runOne("blobStream",async()=>{
    const src=streamOf(["hello"]);
    const b=await consumers.blob(src);
    const web=b.stream();
    const reader2=web.getReader();
    const {value,done}=await reader2.read();
    reader2.releaseLock();
    return {isReadable:web instanceof ReadableStream,bytes:Array.from(value),done};
  });
  await runOne("readableToWeb",async()=>{
    const web=Readable.toWeb(Readable.from([Buffer.from("abc")]));
    const isReadable=web instanceof ReadableStream;
    const reader2=web.getReader();
    const lockedWhile=web.locked;
    let text="";
    while(true){const {value,done}=await reader2.read();if(done)break;text+=Buffer.from(value).toString("utf8");}
    reader2.releaseLock();
    return {isReadable,lockedWhile,lockedAfter:web.locked,text};
  });
  await runOne("lockedErrors",async()=>{
    const web=new ReadableStream({start(c){c.enqueue("a");c.close();}});
    const reader2=web.getReader();
    const results={alias:web.values===web[Symbol.asyncIterator]};
    results.values=(()=>{try{web.values();return {sync:true,ok:true};}catch(err){return {sync:true,threw:errInfo(err)};}})();
    results.getReader=(()=>{try{web.getReader();return {sync:true,ok:true};}catch(err){return {sync:true,threw:errInfo(err)};}})();
    results.asyncIter=(()=>{try{web[Symbol.asyncIterator]();return {sync:true,ok:true};}catch(err){return {sync:true,threw:errInfo(err)};}})();
    const {value,done}=await reader2.read();
    results.alias=value===undefined?false:true;
    await reader2.cancel();
    reader2.releaseLock();
    return results;
  });
  await runOne("reuseAfterRelease",async()=>{
    const web=new ReadableStream({start(c){c.enqueue("x");c.close();}});
    const reader2=web.getReader();
    await reader2.read();
    reader2.releaseLock();
    const text2=await consumers.text(web);
    return {locked:web.locked,text:text2};
  });
  await runOne("plainIterableNoProtoTrap",async()=>{
    let traps=0;
    const iterable={[Symbol.asyncIterator](){return{next(){return Promise.resolve({done:true});}};}};
    const proxy=new Proxy(iterable,{getPrototypeOf(){traps++;return Object.getPrototypeOf(iterable);}});
    const text2=await consumers.text(proxy);
    return {text:text2,traps};
  });
  await runOne("customAsyncIteratorOnLocked",async()=>{
    const web=new ReadableStream({start(c){c.enqueue("a");c.close();}});
    const reader2=web.getReader();
    Object.defineProperty(web,Symbol.asyncIterator,{value:async function*(){yield "ok";},configurable:true});
    const consumed=await consumers.text(web);
    const it=web[Symbol.asyncIterator]();
    const first=await it.next();
    await it.return();
    reader2.releaseLock();
    const rest=await consumers.text(web);
    return {consumed,first:first.value,done:first.done,rest,locked:web.locked};
  });
  const cause=new Error("boom");
  await runOne("iteratorRejection",async()=>{
    const failing={[Symbol.asyncIterator](){return{next(){return Promise.reject(cause);}};}};
    try{await consumers.text(failing);return {resolved:true};}catch(err){
      return {same:err===cause,name:String(err&&err.name),message:String(err&&err.message)};}
  });
  const fake={get locked(){state.lockedGetterCalls++;return true;},[Symbol.asyncIterator](){return{next(){return Promise.resolve({done:true});}};}};
  await runOne("fakeLocked",()=>consumers.text(fake));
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

  assert.equal(Object.keys(ref.methods).length,6);
  for(const key of Object.keys(ref.methods)){
    assert.equal(ref.methods[key].sync,false);
    assert.equal(ref.methods[key].rejected.code,"ERR_INVALID_STATE");
  }
  assert.equal(Object.keys(ref.cases).length,19);
  assert.equal(ref.cases.textInvalidObject.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.cases.jsonInvalidObject.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.cases.iteratorRejection.same,true);
  assert.equal(ref.lockedGetterCalls,0);
  assert.equal(ref.cases.blobStream.isReadable,true);
  assert.equal(ref.cases.readableToWeb.isReadable,true);
  assert.equal(ref.cases.readableToWeb.lockedWhile,true);
  assert.equal(ref.cases.readableToWeb.lockedAfter,false);
  assert.equal(ref.cases.lockedErrors.values.threw.code,"ERR_INVALID_STATE");
  assert.equal(ref.cases.lockedErrors.getReader.threw.code,"ERR_INVALID_STATE");
  assert.equal(ref.cases.lockedErrors.asyncIter.threw.code,"ERR_INVALID_STATE");
  assert.equal(ref.cases.reuseAfterRelease.locked,false);
  assert.equal(ref.cases.plainIterableNoProtoTrap.traps,0);
  assert.equal(ref.cases.customAsyncIteratorOnLocked.first,"ok");
  assert.deepEqual(ref.cases.releaseOnGet,{value:"x",calls:1});
  assert.deepEqual(ref.cases.lockOptions.slice(2),["same","same"]);
  assert.equal(ref.cases.customAsyncIteratorOnLocked.consumed,"ok");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual.cases).length+Object.keys(actual.methods).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
