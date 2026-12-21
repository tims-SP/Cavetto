// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-question-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {PassThrough,Writable}=process.getBuiltinModule('stream');
const callbackModule=process.getBuiltinModule('readline');
const promisesModule=process.getBuiltinModule('readline/promises');
const {setImmediate}=process.getBuiltinModule('timers/promises');
(async()=>{
const state={};
function errShape(error){
  return {
    name:error&&error.name,
    code:error&&error.code,
    cause:error&&error.cause?{name:error.cause.name,code:error.cause.code,message:error.cause.message}:error&&error.cause===undefined?undefined:errShape(error.cause),
  };
}
function stateShape(rl){
  return {
    closed:rl.closed,
    terminal:rl.terminal,
    line:rl.line,
    cursor:rl.cursor,
    lastPrompt:rl.getPrompt(),
  };
}
class TestWritable extends Writable{
  data='';
  _write(chunk,encoding,callback){
    this.data+=chunk.toString();
    callback();
  }
}
function setup(usePromises,opts={}){
  const input=new PassThrough();
  const output=new TestWritable();
  const rl=usePromises
    ? promisesModule.createInterface({input,output,...opts})
    : callbackModule.createInterface({input,output,...opts});
  return {input,output,rl};
}
function askCallback(rl,prompt,opts,extra){
  return Promise.race([setImmediate().then(()=>({pending:true})),new Promise(resolve=>{
    let settled=false;
    const record={};
    const callback=(...args)=>{
      if(settled)return;
      settled=true;
      record.args=args.map(a=>a===undefined?'undefined':a);
      resolve(record);
    };
    try{
      if(opts===undefined&&extra===undefined) rl.question(prompt,callback);
      else if(extra===undefined) rl.question(prompt,opts,callback);
      else rl.question(prompt,opts,extra,callback);
    }catch(error){
      if(!settled){settled=true;record.threw=errShape(error);resolve(record);}
    }
  })]);
}
function askPromise(rl,prompt,opts){
  const record={};
  let promise;
  try{
    promise=opts===undefined?rl.question(prompt):rl.question(prompt,opts);
  }catch(error){
    record.threw=errShape(error);
    return {record,settled:Promise.resolve(record),promise:null};
  }
  const settled=promise.then(
    answer=>{record.answer=answer;record.ok=true;return record;},
    error=>{record.error=errShape(error);record.ok=false;return record;}
  );
  return {record,settled,promise};
}
async function settle(promises){
  await setImmediate();
  await setImmediate();
  return Promise.all(promises.map(p=>Promise.race([p,setImmediate()])));
}

// 1. Callback question: prompt before answer, supplied via rl.write('abc\n').
{
  const {input,output,rl}=setup(false);
  const order=[];
  const pending=askCallback(rl,'P> ');
  rl.write('abc\n');
  const record=await pending;
  order.push('callback');
  state.callbackBasic={order,record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 2. Callback question with no prompt.
{
  const {input,output,rl}=setup(false);
  const pending=askCallback(rl,undefined);
  rl.write('xyz\n');
  const record=await pending;
  state.callbackNoPrompt={record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 3. Callback question where prompt string is empty.
{
  const {input,output,rl}=setup(false);
  const pending=askCallback(rl,'');
  rl.write('e\n');
  const record=await pending;
  state.callbackEmptyPrompt={record,output:output.data};
  rl.close();
  input.end();
}
// 4. Callback question prompt emitted synchronously before write of answer.
{
  const {input,output,rl}=setup(false);
  const pending=askCallback(rl,'sync> ');
  const afterAsk=output.data;
  rl.write('a\n');
  const record=await pending;
  state.callbackPromptSync={afterAsk,record,output:output.data};
  rl.close();
  input.end();
}
// 5. Promise question basic.
{
  const {input,output,rl}=setup(true);
  const {record,settled}=askPromise(rl,'P> ');
  const afterAsk=output.data;
  rl.write('abc\n');
  await settled;
  state.promiseBasic={afterAsk,record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 6. Promise question with abort signal, abort before input.
{
  const {input,output,rl}=setup(true);
  const ac=new AbortController();
  const {record,settled}=askPromise(rl,'abort> ',{signal:ac.signal});
  const afterAsk=output.data;
  ac.abort();
  await settled;
  state.promiseAbortBefore={afterAsk,record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 7. Callback question abort mid (signal), abort after ask then write.
{
  const {input,output,rl}=setup(false);
  const ac=new AbortController();
  const pending=askCallback(rl,'mid> ',{signal:ac.signal});
  const afterAsk=output.data;
  ac.abort();
  const record=await pending;
  state.callbackAbortMid={afterAsk,record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 8. Promise question abort mid after write of partial input (no newline).
{
  const {input,output,rl}=setup(true);
  const ac=new AbortController();
  const {record,settled}=askPromise(rl,'mid2> ',{signal:ac.signal});
  rl.write('ab');
  ac.abort();
  await settled;
  state.promiseAbortMidPartial={record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 9. Abort with pre-aborted signal (before question call).
{
  const {input,output,rl}=setup(true);
  const ac=new AbortController();
  ac.abort();
  const {record,settled}=askPromise(rl,'pre> ',{signal:ac.signal});
  const afterAsk=output.data;
  await settled;
  state.promisePreAborted={afterAsk,record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 10. Callback question missing callback (check synchronous behavior).
{
  const {input,output,rl}=setup(false);
  const result={};
  try{rl.question('bad> ');result.ok=true;}
  catch(error){result.ok=false;result.error=errShape(error);}
  result.output=output.data;
  state.callbackMissing=result;
  rl.close();
  input.end();
}
// 11. Promise question closed interface after close -> rejects or throws.
{
  const {input,output,rl}=setup(true);
  rl.close();
  input.end();
  const {record,settled}=askPromise(rl,'closed> ');
  await settle([settled]);
  state.promiseClosed={record,output:output.data,state:stateShape(rl)};
}
// 12. Callback question on closed interface.
{
  const {input,output,rl}=setup(false);
  rl.close();
  input.end();
  const record=await askCallback(rl,'closedcb> ');
  state.callbackClosed={record,output:output.data,state:stateShape(rl)};
}
// 13. Repeated question on same interface (callback), two sequential.
{
  const {input,output,rl}=setup(false);
  const p1=askCallback(rl,'q1> ');
  rl.write('one\n');
  const r1=await p1;
  const p2=askCallback(rl,'q2> ');
  rl.write('two\n');
  const r2=await p2;
  state.callbackRepeated={r1,r2,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 14. Repeated promise questions sequentially.
{
  const {input,output,rl}=setup(true);
  const a=askPromise(rl,'q1> ');
  rl.write('one\n');
  await a.settled;
  const b=askPromise(rl,'q2> ');
  rl.write('two\n');
  await b.settled;
  state.promiseRepeated={a:a.record,b:b.record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 15. Overlapping questions: second question while first pending.
{
  const {input,output,rl}=setup(true);
  const a=askPromise(rl,'first> ');
  const b=askPromise(rl,'second> ');
  rl.write('a\n');
  rl.write('b\n');
  await settle([a.settled,b.settled]);
  state.promiseOverlap={a:a.record,b:b.record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 16. Answer file-ending (EOF) while question pending.
{
  const {input,output,rl}=setup(true);
  const a=askPromise(rl,'eof> ');
  input.end();
  await settle([a.settled]);
  state.promiseEof={record:a.record,output:output.data,state:stateShape(rl)};
  rl.close();
}
// 17. Abort after settled should be no-op / not throw.
{
  const {input,output,rl}=setup(true);
  const ac=new AbortController();
  const a=askPromise(rl,'done> ',{signal:ac.signal});
  rl.write('ok\n');
  await a.settled;
  const afterAbort={};
  try{ac.abort();afterAbort.ok=true;}
  catch(error){afterAbort.ok=false;afterAbort.error=errShape(error);}
  state.promiseAbortAfter={afterAbort,record:a.record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 18. Invalid question option object types.
{
  const results=[];
  for(const opts of [{signal:null},{signal:undefined},{signal:1},{signal:'x'},{signal:{}},{signal:{aborted:false}}]){
    const {input,output,rl}=setup(true);
    const a=askPromise(rl,'opt> ',opts);
    rl.write('v\n');
    await settle([a.settled]);
    results.push({optsKeys:Object.keys(opts).join(','),signalType:typeof opts.signal,record:a.record,output:output.data});
    rl.close();
    input.end();
  }
  state.invalidOptions=results;
}
// 19. Terminal:false vs terminal:true state and question behavior on nonterminal output.
{
  const {input,output,rl}=setup(true,{terminal:false});
  const before=stateShape(rl);
  const a=askPromise(rl,'term> ');
  rl.write('t\n');
  await a.settled;
  state.nonTerminal={before,record:a.record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 20. Prompt: question with a multiline prompt.
{
  const {input,output,rl}=setup(true);
  const a=askPromise(rl,'l1\nl2> ');
  const afterAsk=output.data;
  rl.write('m\n');
  await a.settled;
  state.multilinePrompt={afterAsk,record:a.record,output:output.data};
  rl.close();
  input.end();
}
// 21. Question after input already has a buffered line (write before question).
{
  const {input,output,rl}=setup(true);
  input.write('preloaded\n');
  await setImmediate();
  const a=askPromise(rl,'late> ');
  await settle([a.settled]);
  state.preloadedInput={record:a.record,output:output.data,state:stateShape(rl)};
  rl.close();
  input.end();
}
// 22. Callback question with prompt as non-string (number) coerced.
{
  const {input,output,rl}=setup(false);
  const pending=askCallback(rl,42);
  rl.write('n\n');
  const record=await pending;
  state.numericPrompt={record,output:output.data};
  rl.close();
  input.end();
}
// 23. Abort error cause preserved via signal.reason.
{
  const {input,output,rl}=setup(true);
  const ac=new AbortController();
  const reason=new Error('custom abort reason');
  reason.code='CUSTOM';
  ac.abort(reason);
  const a=askPromise(rl,'reason> ',{signal:ac.signal});
  await settle([a.settled]);
  state.abortReason={record:a.record,output:output.data};
  rl.close();
  input.end();
}
// 24. Callback then vs sync order: callback should not fire synchronously before write.
{
  const {input,output,rl}=setup(false);
  const order=[];
  const p=new Promise(resolve=>rl.question('order> ',answer=>{order.push('callback:'+answer);resolve();}));
  order.push('after-ask-sync');
  rl.write('o\n');
  order.push('after-write-sync');
  await p;
  order.push('resolved');
  state.callbackOrder={order,output:output.data};
  rl.close();
  input.end();
}
// 25. Promise resolution order relative to setImmediate.
{
  const {input,output,rl}=setup(true);
  const order=[];
  const a=askPromise(rl,'o> ');
  rl.write('o\n');
  order.push('wrote');
  await a.settled;
  order.push('resolved');
  await setImmediate();
  order.push('after-immediate');
  state.promiseOrder={order,output:output.data};
  rl.close();
  input.end();
}
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);
})();`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{[^\r\n]*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
