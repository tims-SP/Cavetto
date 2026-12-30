// Spec: docs/specs/node-compat.md
// Keep failed samples and receipts; compare the same public calls on both engines.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {existsSync,mkdirSync,mkdtempSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async and Node.js 24.24.0");
const directory=process.argv[3] ? resolve(process.argv[3]) : mkdtempSync(join(tmpdir(),"cavetto-watch-recovery-"));
if(process.argv[3]){
  if(existsSync(directory))throw Error("Choose a new evidence directory");
  mkdirSync(directory,{recursive:true,mode:0o700});
}
const probe=join(directory,"entry.cjs");
const script=String.raw`{
 const fs=process.getBuiltinModule("fs"),assert=process.getBuiltinModule("assert");
 const {once}=process.getBuiltinModule("events");
 const root="watch-recovery",filename=root+"/change.txt";
 const trace=[];
 const resources=()=>process.getActiveResourcesInfo().filter(type=>type==="FSEventWrap").length;
 const turn=()=>new Promise(resolve=>setImmediate(resolve));
 async function atCount(expected){
  const deadline=Date.now()+3000;
  while(resources()!==expected&&Date.now()<deadline)await turn();
  assert.strictEqual(resources(),expected,"watch resource count");
 }
 async function failure(kind,missing){
  const baseline=resources();
  const target=missing?root+"/missing":root;
  const options=missing?{}:{signal:{}};
  const code=missing?"ENOENT":"ERR_INVALID_ARG_TYPE";
  for(let index=0;index<16;index++){
   if(kind==="callback")assert.throws(()=>fs.watch(target,options,()=>assert.fail("invalid watch callback")),{code});
   else {
    let iterator;
    await assert.rejects(async()=>{
     iterator=fs.promises.watch(target,options);
     await iterator.next();
    },{code});
    if(iterator)await iterator.return();
   }
  }
  await atCount(baseline);
  trace.push([kind,missing?"missing-path":"invalid-signal",16,code,resources()-baseline]);
 }
 async function change(kind){
  const baseline=resources();
  if(kind==="callback"){
   let count=0;
   let watcher,resolveEvent,failEvent;
   const event=new Promise((resolve,reject)=>{resolveEvent=resolve;failEvent=reject;});
   // Attach rejection handlers now; the original promises are still awaited below.
   event.catch(()=>{});
   watcher=fs.watch(root,(type,name)=>{
    count++;watcher.close();resolveEvent([type,String(name)]);
   });
   watcher.on("error",failEvent);
   const closed=once(watcher,"close");
   closed.catch(()=>{});
   const timeout=setTimeout(()=>{watcher.close();failEvent(Error("watch change timeout"));},3000);
   try {
    await atCount(baseline+1);
    fs.appendFileSync(filename,"x");
    const observed=await event;
    await closed;
    await atCount(baseline);
    assert.deepStrictEqual(observed,["change","change.txt"]);
    assert.strictEqual(count,1);
    trace.push([kind,"change",observed,count,resources()-baseline]);
   } finally {clearTimeout(timeout);watcher.close();}
  } else {
   const controller=new AbortController();
   const iterator=fs.promises.watch(root,{signal:controller.signal});
   const timeout=setTimeout(()=>controller.abort("watch change timeout"),3000);
   try {
    const pending=iterator.next();
    pending.catch(()=>{});
    await atCount(baseline+1);
    fs.appendFileSync(filename,"x");
    const observed=await pending;
    assert.strictEqual(observed.done,false);
    assert.strictEqual(observed.value.eventType,"change");
    assert.strictEqual(observed.value.filename,"change.txt");
    await iterator.return();
    const terminal=await iterator.next();
    assert.strictEqual(terminal.done,true);
    await atCount(baseline);
    trace.push([kind,"change",[observed.value.eventType,String(observed.value.filename)],1,resources()-baseline]);
   } finally {clearTimeout(timeout);controller.abort("watch cleanup");await iterator.return();}
  }
 }
 async function abort(kind){
  const baseline=resources(),controller=new AbortController(),reason="watch revoked";
  if(kind==="callback"){
   const watcher=fs.watch(root,{signal:controller.signal});
   let closes=0;watcher.on("close",()=>closes++);
   const closed=once(watcher,"close");
   controller.abort(reason);
   await closed;await atCount(baseline);
   assert.strictEqual(closes,1);
   trace.push([kind,"abort",closes,resources()-baseline]);
  } else {
   const iterator=fs.promises.watch(root,{signal:controller.signal});
   const pending=iterator.next();
   await atCount(baseline+1);
   controller.abort(reason);
   await assert.rejects(pending,error=>error.code==="ABORT_ERR"&&error.cause===reason);
   await iterator.return();await atCount(baseline);
   trace.push([kind,"abort","ABORT_ERR",true,resources()-baseline]);
  }
 }
 function report(status,payload){
  const line=JSON.stringify({status,payload:JSON.stringify(payload)});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
  else console.log("result="+line);
 }
 (async()=>{
  fs.mkdirSync(root,{recursive:true});fs.writeFileSync(filename,"seed");
  for(const kind of ["callback","promise"]){
   await failure(kind,false);await change(kind);
   await failure(kind,true);await change(kind);
   await abort(kind);
  }
  report("PASS",{trace,remaining:resources()});
 })().catch(error=>report("FAIL",{message:String(error.stack||error),trace,remaining:resources()}));
}`;
writeFileSync(probe,script);
function run(label:string,command:string,args:string[]){
  const cwd=join(directory,label);mkdirSync(cwd,{mode:0o700});
  const result=spawnSync(command,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  writeFileSync(join(directory,label+".first.log"),(result.stdout??"")+(result.stderr??""));
  const line=result.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(result.status===0&&line,result.error?.message??"Watch run failed; inspect "+directory);
  const response=JSON.parse(line);
  assert.equal(response.status,"PASS",response.payload);
  return JSON.parse(response.payload);
}
const reference=run("reference",process.execPath,[probe]);
const actual=run("native",resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(directory,"native-profile")]);
assert.deepEqual(actual,reference);
writeFileSync(join(directory,"comparison.json"),JSON.stringify({node:process.version,matched:true,reference,actual},null,2)+"\n");
console.log(JSON.stringify({status:"PASS",node:process.version,cases:actual.trace.length,remaining:actual.remaining,directory}));
