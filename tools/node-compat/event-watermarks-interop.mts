// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-event-watermarks-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const {EventEmitter,on}=process.getBuiltinModule('events');
const {createInterface}=process.getBuiltinModule('readline');

const WATERMARK=Symbol.for('nodejs.watermarkData');

function snapshot(iterator){
  const data=iterator[WATERMARK];
  if(data===undefined)return null;
  return {
    size:data.size,
    high:data.high,
    low:data.low,
    isPaused:data.isPaused,
  };
}

async function run(){
  const state={};
  const source=new EventEmitter();
  const transitions=[];
  source.pause=()=>transitions.push("pause");
  source.resume=()=>transitions.push("resume");
  const drained=on(source,"value",{close:["end"],highWaterMark:1});
  source.emit("value",1);
  source.emit("value",2);
  source.emit("end");
  const items=[];
  for await(const [value] of drained) items.push(value);
  state.closedQueue={items,transitions,data:snapshot(drained)};

  const ee=new EventEmitter();
  ee.pause=()=>ee.emit('pause');
  ee.resume=()=>ee.emit('resume');
  const events=[];
  let pauseCount=0;
  let resumeCount=0;
  ee.on('pause',()=>{pauseCount++;events.push('pause');});
  ee.on('resume',()=>{resumeCount++;events.push('resume');});

  const iterator=on(ee,'data',{close:['end'],highWaterMark:2,lowWaterMark:2});
  state.initialSnapshot=snapshot(iterator);

  ee.emit('data',1);
  ee.emit('data',2);
  state.snapshotAfterTwo=snapshot(iterator);
  ee.emit('data',3);
  state.snapshotAfterThree=snapshot(iterator);

  const first=await iterator.next();
  state.firstValue=first.value;
  state.firstDone=first.done;
  state.snapshotAfterOne=snapshot(iterator);

  const second=await iterator.next();
  state.secondValue=second.value;
  state.secondDone=second.done;
  state.snapshotAfterTwoConsumed=snapshot(iterator);

  const third=await iterator.next();
  state.thirdValue=third.value;
  state.thirdDone=third.done;
  state.snapshotAfterThreeConsumed=snapshot(iterator);

  ee.emit('end');
  const fourth=await iterator.next();
  state.fourthValue=fourth.value;
  state.fourthDone=fourth.done;
  state.snapshotAfterClose=snapshot(iterator);

  const fifth=await iterator.next();
  state.fifthValue=fifth.value;
  state.fifthDone=fifth.done;

  state.pauseCount=pauseCount;
  state.resumeCount=resumeCount;
  state.events=events;

  const ee2=new EventEmitter();
  ee2.pause=()=>ee2.emit('pause');
  ee2.resume=()=>ee2.emit('resume');
  const iterator2=on(ee2,'data',{close:['end'],highWaterMark:2,lowWaterMark:2});
  const pending=iterator2.next();
  state.pendingSnapshotBeforeClose=snapshot(iterator2);
  ee2.emit('data','a');
  const pendingResult=await pending;
  state.pendingValue=pendingResult.value;
  state.pendingDone=pendingResult.done;
  ee2.emit('data','b');
  ee2.emit('data','c');
  ee2.emit('end');
  const queuedDrain=await iterator2.next();
  state.queuedDrainValue=queuedDrain.value;
  state.queuedDrainDone=queuedDrain.done;
  const queuedDrain2=await iterator2.next();
  state.queuedDrain2Value=queuedDrain2.value;
  state.queuedDrain2Done=queuedDrain2.done;
  state.pendingSnapshotAfterClose=snapshot(iterator2);

  state.invalidOptions=[];
  for(const opts of [
    {highWaterMark:0},
    {highWaterMark:'2'},
    {highWaterMark:1.5},
    {highWaterMark:-1},
    {highWaterMark:NaN},
    {lowWaterMark:0},
    {lowWaterMark:'2'},
    {lowWaterMark:1.5},
    {lowWaterMark:NaN},
  ]){
    const e=new EventEmitter();
    e.pause=()=>e.emit('pause');
    e.resume=()=>e.emit('resume');
    try{
      const it=on(e,'data',{close:['end'],...opts});
      state.invalidOptions.push([opts,{threw:false,snapshot:snapshot(it)}]);
    }catch(err){
      state.invalidOptions.push([opts,{threw:true,name:err.name,code:err.code,message:err.message}]);
    }
  }

  const aliases=[];
  for(const key of ['highWaterMark','highWatermark','lowWaterMark','lowWatermark']){
    const e=new EventEmitter();
    e.pause=()=>e.emit('pause');
    e.resume=()=>e.emit('resume');
    const it=on(e,'data',{close:['end'],[key]:2});
    aliases.push([key,snapshot(it)]);
  }
  state.aliases=aliases;

  const input=new EventEmitter();
  input.pause=function(){this.paused=true;};
  input.resume=function(){this.paused=false;};
  input.paused=false;
  const rl=createInterface({input,crlfDelay:Infinity});
  const lines=[];
  rl.on('line',line=>lines.push(line));
  input.emit('data','hello\n');
  input.emit('data','world\n');
  rl.close();
  state.readlineLines=lines;
  state.readlinePaused=input.paused;

  const input2=new EventEmitter();
  input2.pause=function(){this.paused=true;};
  input2.resume=function(){this.paused=false;};
  const rl2=createInterface({input:input2});
  state.rl2IteratorIdentity=rl2[Symbol.asyncIterator]()===rl2[Symbol.asyncIterator]();
  const lines2=[];
  rl2.on('line',line=>lines2.push(line));
  input2.emit('data','one\ntwo\n');
  const rl2Iterator=rl2[Symbol.asyncIterator]();
  rl2.close();
  const lineA=await rl2Iterator.next();
  const lineB=await rl2Iterator.next();
  state.readlineSimple=lines2;
  state.readlineSimpleIterator=[lineA.value,lineA.done,lineB.value,lineB.done];

  state.readlineTimeouts=[];
  for(const escapeCodeTimeout of [undefined,-1,0,NaN]){
    const input3=new EventEmitter();
    input3.pause=function(){this.paused=true;};
    input3.resume=function(){this.paused=false;};
    try{
      const rl3=createInterface({input:input3,escapeCodeTimeout});
      const result={escapeCodeTimeout,threw:false,actual:rl3.escapeCodeTimeout};
      rl3.close();
      state.readlineTimeouts.push(result);
    }catch(err){
      state.readlineTimeouts.push({escapeCodeTimeout,threw:true,name:err.name,code:err.code,message:err.message});
    }
  }

  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
}
run().catch(err=>{
  const answer=JSON.stringify({status:"FAIL",payload:String(err&&err.stack||err)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
  process.exitCode=1;
});`;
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
  assert.equal(ref.initialSnapshot.isPaused,false);
  assert.equal(ref.snapshotAfterTwo.size,2);
  assert.equal(ref.snapshotAfterThree.isPaused,true);
  assert.equal(ref.pauseCount,1);
  assert.equal(ref.resumeCount,1);
  assert.deepEqual(ref.firstValue,[1]);
  assert.deepEqual(ref.secondValue,[2]);
  assert.deepEqual(ref.thirdValue,[3]);
  assert.equal(ref.fourthDone,true);
  assert.deepEqual(ref.queuedDrainValue,["b"]);
  assert.equal(ref.queuedDrainDone,false);
  assert.deepEqual(ref.queuedDrain2Value,["c"]);
  assert.equal(ref.queuedDrain2Done,false);
  assert.equal(ref.fifthDone,true);
  assert.deepEqual(ref.readlineLines,["hello","world"]);
  assert.deepEqual(ref.readlineSimple,["one","two"]);
  assert.equal(ref.rl2IteratorIdentity,true);
  assert.deepEqual(ref.readlineSimpleIterator,["one",false,"two",false]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",pauseCount:ref.pauseCount,resumeCount:ref.resumeCount}));
}finally{rmSync(dir,{recursive:true,force:true})}

