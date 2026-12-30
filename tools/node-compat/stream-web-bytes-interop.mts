// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-stream-web-bytes-"));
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
  const {Readable,Duplex,Writable}=require("stream");
  const state={};

  try{Readable.toWeb(new Readable({read(){this.push(null);}}),{type:"wrong type"});}
  catch(err){state.invalidType={name:err.name,code:err.code};}

  const aliasWeb=Readable.toWeb(new Readable({read(){this.push(null);}}),{type:"bytes"});
  state.typeAlias=aliasWeb instanceof ReadableStream;
  await aliasWeb.cancel();

  const bufStream=new Readable({read(){}});
  bufStream.push(Buffer.from([1,2,3,4,5,6]));
  bufStream.push(null);
  const bufReader=Readable.toWeb(bufStream,{type:"bytes"}).getReader({mode:"byob"});
  const buf=await bufReader.read(new Uint8Array(8));
  state.bufferChunk={done:buf.done,kind:buf.value.constructor.name,bytes:Array.from(buf.value)};

  const subStream=new Readable({read(){}});
  subStream.push(Buffer.from([9,8,7,6,5,4,3,2]));
  subStream.push(null);
  const subReader=Readable.toWeb(subStream,{type:"bytes"}).getReader({mode:"byob"});
  const first=await subReader.read(new Uint8Array(4));
  const rest=await subReader.read(new Uint8Array(8));
  state.byobPartial={first:{kind:first.value.constructor.name,bytes:Array.from(first.value)},rest:{kind:rest.value.constructor.name,bytes:Array.from(rest.value)}};
  await subReader.cancel();

  const emptyStream=new Readable({read(){this.push(null);}});
  const emptyReader=Readable.toWeb(emptyStream,{type:"bytes"}).getReader({mode:"byob"});
  const emptyRead=await emptyReader.read(new Uint8Array(4));
  state.eofEmpty={done:emptyRead.done,kind:emptyRead.value.constructor.name,length:emptyRead.value.length,isUint8:emptyRead.value instanceof Uint8Array};

  const eofStream=new Readable({read(){}});
  eofStream.push(Buffer.from([1,2]));
  eofStream.push(null);
  const eofReader=Readable.toWeb(eofStream,{type:"bytes"}).getReader({mode:"byob"});
  const r1=await eofReader.read(new Uint8Array(4));
  const r2=await eofReader.read(new Uint8Array(4));
  state.eofNonEmpty={r1:{done:r1.done,bytes:Array.from(r1.value)},r2:{done:r2.done,kind:r2.value.constructor.name,length:r2.value.length,isUint8:r2.value instanceof Uint8Array}};

  const cancelStream=new Readable({read(){}});
  const cancelWeb=Readable.toWeb(cancelStream,{type:"bytes"});
  const cancelReader=cancelWeb.getReader({mode:"byob"});
  await cancelReader.cancel("bye");
  state.cancelPropagation={destroyed:cancelStream.destroyed};

  const error=new Error("source boom");
  const errStream=new Readable({read(){this.destroy(error);}});
  const errReader=Readable.toWeb(errStream,{type:"bytes"}).getReader({mode:"byob"});
  let caught=null;
  try{await errReader.read(new Uint8Array(4));}catch(err){caught=err;}
  state.sourceError={same:caught===error,message:caught&&caught.message};

  const duStream=new Duplex({read(){this.push(Buffer.from([11,12]));this.push(null);},write(_c,_e,cb){cb();}});
  const duWeb=Duplex.toWeb(duStream,{readableType:"bytes"});
  const duReader=duWeb.readable.getReader({mode:"byob"});
  const duRead=await duReader.read(new Uint8Array(4));
  state.duplexReadable={done:duRead.done,kind:duRead.value.constructor.name,bytes:Array.from(duRead.value)};
  duReader.releaseLock();
  await duWeb.writable.getWriter().close();

  const earlyStream=new Readable({read(){this.push(Buffer.from([1,2,3]));}});
  const earlyReader=Readable.toWeb(earlyStream,{type:"bytes"}).getReader({mode:"byob"});
  earlyStream.destroy();
  let earlyErr=null;
  try{await earlyReader.read(new Uint8Array(4));}catch(err){earlyErr=err;}
  state.prematureClose={name:earlyErr&&earlyErr.name,causeName:earlyErr&&earlyErr.cause&&earlyErr.cause.name,code:earlyErr&&earlyErr.cause&&earlyErr.cause.code};

  const undefStream=new Readable({read(){}});
  const undefReader=Readable.toWeb(undefStream,{type:"bytes"}).getReader({mode:"byob"});
  await undefReader.cancel();
  state.cancelUndefined={errored:undefStream.errored?.code,destroyed:undefStream.destroyed};

  const reasonErr=new Error("cancel reason");
  const reasonStream=new Readable({read(){}});
  const reasonReader=Readable.toWeb(reasonStream,{type:"bytes"}).getReader({mode:"byob"});
  await reasonReader.cancel(reasonErr);
  state.cancelIdentity={same:reasonStream.errored===reasonErr};
  {
    const failure=new Error("deferred destroy");
    const source=new Readable({read(){},destroy(error,done){setImmediate(()=>done(error));}});
    const closed=new Promise(resolve=>source.once("close",resolve));
    const reader=Readable.toWeb(source).getReader();
    source.destroy(failure);
    await reader.cancel();
    await closed;
    state.cancelDuringDestroy=[source.errored===failure,source.emit("error",new Error("late"))];
  }

  const plainStream=new Readable({read(){}});
  plainStream.push(Buffer.from([7,8,9]));
  plainStream.push(null);
  const plainReader=Readable.toWeb(plainStream).getReader();
  const plain=await plainReader.read();
  state.plainCopy={kind:plain.value.constructor.name,bytes:Array.from(plain.value),isBuffer:Buffer.isBuffer(plain.value)};
  await plainReader.cancel();

  const objects=[{a:1},{b:2}];
  const objStream=new Readable({objectMode:true,read(){}});
  for(const o of objects)objStream.push(o);
  objStream.push(null);
  const objReader=Readable.toWeb(objStream).getReader();
  const o1=await objReader.read();
  const o2=await objReader.read();
  state.objectMode={same1:o1.value===objects[0],same2:o2.value===objects[1]};
  await objReader.cancel();

  const invalidArg=(fn)=>{try{fn();return null;}catch(err){return {name:err.name,code:err.code};}};
  state.invalidArgs={
    streamNull:invalidArg(()=>Readable.toWeb(null)),
    writableNull:invalidArg(()=>Writable.toWeb(null)),
    invalidSink:invalidArg(()=>Writable.toWeb({write(){}})),
    optionsNull:invalidArg(()=>Readable.toWeb(new Readable({read(){this.push(null);}}),null)),
    optionsArray:invalidArg(()=>Readable.toWeb(new Readable({read(){this.push(null);}}),[])),
    strategyBad:invalidArg(()=>Readable.toWeb(new Readable({read(){this.push(null);}}),{strategy:1})),
    typeNull:invalidArg(()=>Readable.toWeb(new Readable({read(){this.push(null);}}),{type:null}))
  };

  const widthStream=new Readable({read(){}});
  const srcBuf=Buffer.from([1,2,3,4,5,6]);
  widthStream.push(srcBuf);
  widthStream.push(null);
  const widthReader=Readable.toWeb(widthStream,{type:"bytes"}).getReader({mode:"byob"});
  const widthView=new Uint8Array(8);
  const w1=await widthReader.read(widthView.subarray(0,2));
  const w2=await widthReader.read(new Uint8Array(8));
  const w3=await widthReader.read(new Uint8Array(8));
  state.byobWidthEof={first:{done:w1.done,bytes:Array.from(w1.value),byteOffset:w1.value.byteOffset},
    second:{done:w2.done,bytes:Array.from(w2.value)},
    eof:{done:w3.done,kind:w3.value.constructor.name,length:w3.value.length},
    sourceUnmutated:Array.from(srcBuf)};

  const duAlias=new Duplex({read(){this.push(null);},write(_c,_e,cb){cb();}});
  const duAliasWeb=Duplex.toWeb(duAlias,{type:"bytes"});
  const aliasReader=duAliasWeb.readable.getReader({mode:"byob"});
  state.duplexAlias=(await aliasReader.read(new Uint8Array(4))).done;
  aliasReader.releaseLock();
  await duAliasWeb.writable.getWriter().close();
  state.invalidArgs.duplex=invalidArg(()=>Duplex.toWeb({}));
  state.invalidArgs.duplexOptions=invalidArg(()=>Duplex.toWeb(new Duplex({read(){}}),null));
  state.writerModes=[];
  for(const objectMode of [false,true]){
    const chunks=[];
    const sink=new Writable({objectMode,highWaterMark:8,write(chunk,_enc,done){
      chunks.push(objectMode ? chunk : Array.from(chunk));
      done();
    }});
    const writer=Writable.toWeb(sink).getWriter();
    const initial=writer.desiredSize;
    const writing=writer.write(objectMode ? {id:1} : new Uint8Array([1,2,3]).buffer);
    const remaining=writer.desiredSize;
    await writing;
    await writer.close();
    state.writerModes.push({initial,remaining,chunks});
  }
  {
    const failure=new Error("stalled write");
    let started;
    const writing=new Promise(resolve=>{started=resolve;});
    const sink=new Writable({highWaterMark:1,write(){started();}});
    const writer=Writable.toWeb(sink).getWriter();
    const written=writer.write(new Uint8Array([1])).catch(err=>err===failure);
    const closed=writer.closed.catch(err=>err===failure);
    await writing;
    sink.destroy(failure);
    state.failedWrite=await Promise.all([written,closed]);
  }
  {
    const sink=new Writable({write(_c,_enc,done){done();}});
    const writer=Writable.toWeb(sink).getWriter();
    const failure=new Error("first failure");
    const closed=writer.closed.catch(err=>err===failure);
    sink.emit("error",failure);
    sink.emit("error",new Error("late failure"));
    state.lateError=await closed;
    sink.destroy();
  }
  {
    const failure=new Error("synchronous sink error");
    const sink=new Writable({highWaterMark:1,write(_c,_enc,done){
      this.emit("error",failure);
      setImmediate(done);
    }});
    const writer=Writable.toWeb(sink).getWriter();
    const closed=writer.closed.catch(err=>err===failure);
    const written=writer.write(new Uint8Array([1])).then(()=>"drained",err=>err===failure);
    state.syncError=await Promise.all([written,closed]);
    sink.destroy();
  }
  {
    const failure=new Error("drain listener error");
    const sink=new Writable({highWaterMark:1,write(_chunk,_encoding,done){setImmediate(done);}});
    const writer=Writable.toWeb(sink).getWriter();
    sink.on("drain",()=>sink.emit("error",failure));
    const closed=writer.closed.catch(err=>err===failure);
    const written=writer.write(new Uint8Array([1])).then(()=>"drained",err=>err===failure);
    state.drainError=await Promise.all([written,closed]);
    sink.destroy();
  }
  state.closedWriters=[];
  for(const mode of ["destroyed","ended","disabled"]){
    const stream = mode === "disabled"
      ? new Duplex({writable:false,read(){this.push(null);}})
      : new Writable({write(_c,_e,done){done();}});
    if(mode==="destroyed")stream.destroy();
    if(mode==="ended")stream.end();
    const writer=Writable.toWeb(stream).getWriter();
    await writer.closed;
    state.closedWriters.push([mode,writer.desiredSize]);
    writer.releaseLock();
  }
  state.closedSides=[];
  for(const mode of ["destroyed","readableDisabled","writableDisabled"]){
    const pair=new Duplex({readable:mode!=="readableDisabled",writable:mode!=="writableDisabled",
      read(){this.push(null);},write(_c,_e,cb){cb();}});
    if(mode==="destroyed")pair.destroy();
    const web=Duplex.toWeb(pair,{readableType:"bytes"});
    const rd=web.readable.getReader({mode:"byob"});
    const wr=web.writable.getWriter();
    if(mode==="readableDisabled")await wr.close();
    await wr.closed;
    state.closedSides.push([mode,(await rd.read(new Uint8Array(8))).done]);
  }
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

  assert.equal(ref.invalidType.code,"ERR_INVALID_ARG_VALUE");
  assert.deepEqual(ref.byobPartial.first.bytes,[9,8,7,6]);
  assert.equal(ref.eofEmpty.done,true);
  assert.equal(ref.eofNonEmpty.r2.done,true);
  assert.equal(ref.sourceError.same,true);
  assert.deepEqual(ref.writerModes,[
    {initial:8,remaining:5,chunks:[[1,2,3]]},
    {initial:8,remaining:7,chunks:[{id:1}]},
  ]);
  assert.deepEqual(ref.failedWrite,[true,true]);
  assert.equal(ref.lateError,true);
  assert.deepEqual(ref.drainError,["drained",true]);
  assert.equal(ref.closedSides.length,3);
  assert.ok(ref.closedSides.every((side:[string,boolean])=>side[1]));
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
