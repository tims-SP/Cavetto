// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-stream-state-"));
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
  const state={eventNames:{},defaultEncoding:{},paused:[]};
  const reader=new Readable({read(){}});
  state.paused.push(reader.isPaused());
  reader.on("data",()=>{});
  state.paused.push(reader.isPaused());
  reader.pause();
  state.paused.push(reader.isPaused());
  reader.resume();
  state.paused.push(reader.isPaused());
  reader.destroy();
  const sym=Symbol("custom");
  const noop=()=>{};
  const namesToKeys=names=>names.map(name=>String(name));

  for(const [label,make] of [["Readable",options=>new Readable(options)],["Writable",options=>new Writable(options)],["Duplex",options=>new Duplex(options)]]){
    const stream=make();
    const initial=namesToKeys(stream.eventNames());

    stream.on("foo",noop);
    stream.on("data",noop);
    stream.on("3",noop);
    stream.on(sym,noop);
    stream.on("error",noop);
    stream.once("finish",noop);
    stream.on("drain",noop);
    const subscribed=namesToKeys(stream.eventNames());

    stream.removeListener("foo",noop);
    const afterRemove=namesToKeys(stream.eventNames());

    stream.emit("finish");
    const afterOnce=namesToKeys(stream.eventNames());

    stream.destroy();
    state.eventNames[label]={initial,subscribed,afterRemove,afterOnce};
  }

  const encodings=[undefined,null,0,false,"","utf8","utf-8","hex","bad"];
  for(const [label,make] of [["Readable",options=>new Readable(options)],["Writable",options=>new Writable(options)],["Duplex",options=>new Duplex(options)]]){
    const records=[];
    for(const value of encodings){
      const options=value===undefined?{}:{defaultEncoding:value};
      let stream;
      let threwCode=null;
      let threwMessage=null;
      try{
        stream=make(options);
      }catch(err){
        threwCode=err&&err.code!==undefined?String(err.code):null;
        threwMessage=String(err&&err.message);
      }
      const record={
        input:value===undefined?"__undefined__":String(value),
        inputType:value===undefined?"undefined":typeof value,
        threw:threwCode!==null,
        code:threwCode,
        message:threwMessage,
      };
      if(stream){
        record.destroyedAfterConstruction=false;
        try{
          stream.destroy();
          record.destroyedAfterConstruction=stream.destroyed===true;
        }catch(err){
          record.destroyedAfterConstruction=false;
          record.destroyError=String(err);
        }
      }
      records.push(record);
    }
    state.defaultEncoding[label]=records;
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

  assert.deepEqual(ref.paused,[false,false,true,false]);
  assert.deepEqual(actual.paused,ref.paused);
  for(const label of ["Readable","Writable","Duplex"]){
    const refNames=ref.eventNames[label];
    const actualNames=actual.eventNames[label];
    assert.deepEqual(actualNames,refNames,label+" eventNames mismatch");
    assert.equal(actualNames.subscribed.length,7,"subscribed names must be explicit");
  }

  const encodings=[undefined,null,0,false,"","utf8","utf-8","hex","bad"];
  for(const label of ["Readable","Writable","Duplex"]){
    const refRecords=ref.defaultEncoding[label];
    const actualRecords=actual.defaultEncoding[label];
    assert.equal(actualRecords.length,encodings.length,label+" defaultEncoding record count");
    assert.deepEqual(actualRecords,refRecords,label+" defaultEncoding mismatch");
    for(let i=0;i<encodings.length;i++){
      const value=encodings[i];
      const actualRecord=actualRecords[i];
      assert.equal(actualRecord.inputType,value===undefined?"undefined":typeof value,label+" input type");
      if(value==="bad"){
        assert.equal(actualRecord.threw,true,label+" invalid defaultEncoding must throw");
        assert.equal(actualRecord.code,"ERR_UNKNOWN_ENCODING",label+" invalid defaultEncoding code");
      }else if(actualRecord.threw){
        assert.notEqual(actualRecord.code,null,label+" throw must carry code");
      }else{
        assert.equal(actualRecord.destroyedAfterConstruction,true,label+" successful stream must be destroyed");
      }
    }
  }

  console.log(JSON.stringify({status:"PASS",paused:ref.paused,streams:Object.keys(actual.eventNames),encodingCases:encodings.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
