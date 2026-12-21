// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-custom-event-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const state={};
const capture=f=>{try{const value=f();return {ok:true,value};}catch(e){return {ok:false,name:e.name,code:e.code??null,message:e.message};}};
const summarize=v=>{
  if(v===undefined)return "undefined";
  if(v===null)return "null";
  if(Array.isArray(v))return v.map(summarize);
  if(typeof v==="object")return Object.prototype.toString.call(v);
  if(typeof v==="string"||typeof v==="boolean"||typeof v==="number")return v;
  return typeof v;
};
state.receivers=[];
for (const C of [Event,CustomEvent]) for(const receiver of [{},null,Object.create(Event.prototype)]){
  const getters=["target","currentTarget","srcElement","type","cancelable","defaultPrevented","timeStamp","returnValue","bubbles","composed","eventPhase","cancelBubble",...(C===CustomEvent?["detail"]:[])];
  for(const name of getters) state.receivers.push(capture(()=>summarize(Reflect.get(C.prototype,name,receiver))));
  for(const method of ["preventDefault","stopPropagation","stopImmediatePropagation","composedPath"]) state.receivers.push(capture(()=>summarize(Reflect.apply(C.prototype[method],receiver,[]))));
  state.receivers.push(capture(()=>Reflect.set(C.prototype,"cancelBubble",true,receiver)));
}
state.newNoArg=capture(()=>new Event());
state.newPrimitive=capture(()=>new Event("x",true));
state.initNoArg=capture(()=>new Event("x").initEvent());
state.initUndefined=capture(()=>{const e=new Event("x");e.initEvent(undefined);return e.type});
state.normalCancellation= capture(()=>{
  const target=new EventTarget();
  const event=new Event("normal",{cancelable:true});
  const log=[];
  target.addEventListener("normal",e=>{
    log.push("listener");
    e.preventDefault();
    log.push({prevented:e.defaultPrevented});
  });
  const result=target.dispatchEvent(event);
  return {result,log,prevented:event.defaultPrevented};
});
state.normalDispatchOrdering=capture(()=>{
  const target=new EventTarget();
  const event=new Event("order");
  const log=[];
  target.addEventListener("order",()=>log.push("first"));
  target.addEventListener("order",()=>log.push("second"));
  target.dispatchEvent(event);
  return log;
});
state.inspected=capture(()=>{
  const inspect=process.getBuiltinModule("util").inspect;
  const out=[];
  for(const C of [Event,CustomEvent]){
    const e=new C("inspect",{detail:{k:1},bubbles:true,cancelable:true});
    const normalize=s=>String(s).replace(/\s/g,"").replace(String(e.timeStamp),"<time>");
    for(const phase of ["before","after"]){
      if(phase==="after") e.preventDefault();
      for(const depth of [-1,0,1,2]) out.push({name:C.name,depth,phase,result:normalize(inspect(e,{depth}))});
    }
  }
  return out;
});
state.constructorShape = capture(()=>{
  const desc=Object.getOwnPropertyDescriptor(globalThis,"CustomEvent");
  return {
    exists:typeof CustomEvent==="function",
    extendsEvent:Object.getPrototypeOf(CustomEvent)===Event,
    protoChain:Object.getPrototypeOf(CustomEvent.prototype)===Event.prototype,
    name:CustomEvent.name,
    length:CustomEvent.length,
    configurable:desc.configurable,
    writable:desc.writable,
    protoTag:Object.prototype.toString.call(new CustomEvent("x")),
    ownKeys:Object.keys(CustomEvent.prototype).sort(),
    detailDescriptor:(()=>{const d=Object.getOwnPropertyDescriptor(CustomEvent.prototype,"detail");return {enumerable:d.enumerable,configurable:d.configurable,set:d.set===undefined,getter:d.get.name};})(),
  };
});
state.defaults = capture(()=>{
  const e=new CustomEvent("tick");
  return {type:e.type,detail:e.detail,bubbles:e.bubbles,cancelable:e.cancelable,composed:e.composed,
    defaultPrevented:e.defaultPrevented,isTrusted:e.isTrusted,returnValue:e.returnValue,target:e.target,currentTarget:e.currentTarget,eventPhase:e.eventPhase};
});
state.nullDetail = capture(()=>{
  const e=new CustomEvent("tick",{detail:null});
  return {detail:e.detail,isNull:e.detail===null};
});
state.undefinedDetail = capture(()=>({detail:new CustomEvent("tick",{detail:undefined}).detail}));
state.falseDetail = capture(()=>{
  const e=new CustomEvent("tick",{detail:false});
  return {detail:e.detail,isFalse:e.detail===false,summarized:summarize(e.detail)};
});
state.zeroDetail = capture(()=>{
  const e=new CustomEvent("tick",{detail:0});
  return {detail:e.detail,isZero:e.detail===0,summarized:summarize(e.detail)};
});
state.payloadIdentity = capture(()=>{
  const payload={answer:42};const e=new CustomEvent("payload",{detail:payload});
  payload.changed=true;
  return {same:e.detail===payload,changed:e.detail.changed,value:e.detail.answer};
});
state.nullInit = capture(()=>{
  const e=new CustomEvent("n",null);
  return {detail:e.detail,bubbles:e.bubbles,cancelable:e.cancelable};
});
state.getterDetail = capture(()=>{
  let reads=0;const init={get detail(){reads++;return {k:1};}};
  const e=new CustomEvent("g",init);
  return {reads,k:e.detail.k};
});
state.coercion = capture(()=>{
  const e=new CustomEvent(123,{bubbles:1,cancelable:"",composed:1,detail:"d"});
  return {type:e.type,bubbles:e.bubbles,cancelable:e.cancelable,composed:e.composed,detail:e.detail};
});
state.setDetail = capture(()=>{
  try{const e=new CustomEvent("w",{detail:1});e.detail=9;return "accepted";}
  catch(e){return {name:e.name,isTypeError:e instanceof TypeError};}
});
state.invalidNoArg = capture(()=>{new CustomEvent();});
state.invalidOptions = capture(()=>{
  const results=[];
  for(const value of [1,"str",true,false,()=>{},Symbol("s"),1n]) {
    const r=capture(()=>new CustomEvent("x",value));
    results.push({type:typeof value,ok:r.ok,name:r.name,code:r.code});
  }
  return results;
});
state.invalidGetterCall = capture(()=>{
  let onProto="ok",onEvent="ok";
    try{CustomEvent.prototype.detail;}catch(e){onProto={name:e.name,code:e.code};}
  try{Object.getOwnPropertyDescriptor(CustomEvent.prototype,"detail").get.call(new Event("x"));}catch(e){onEvent={name:e.name,code:e.code};}
  return {onProto,onEvent};
});
state.invalidInvoke = capture(()=>{
  try{Reflect.apply(CustomEvent,null,["x"]);return "accepted";}
  catch(e){return {name:e.name,isTypeError:e instanceof TypeError};}
});
state.cancelation = capture(()=>{
  const target=new EventTarget();let seen=[];let once=0;
  const event=new CustomEvent("cancel",{detail:{id:1},cancelable:true});
  target.addEventListener("cancel",e=>{
    once++;
    seen.push({same:e===event,detailSame:e.detail===event.detail,target:e.target===target,currentTarget:e.currentTarget===target,eventPhase:e.eventPhase,composedPath:e.composedPath().length});
    e.preventDefault();
    seen.push({prevented:e.defaultPrevented});
  });
  const result=target.dispatchEvent(event);
  return {result,seen,once,defaultPrevented:event.defaultPrevented,target:event.target===target,currentTarget:event.currentTarget,eventPhase:event.eventPhase};
});
state.nonCancelable = capture(()=>{
  const target=new EventTarget();const event=new CustomEvent("nc",{detail:{}});
  target.addEventListener("nc",e=>e.preventDefault());
  return {result:target.dispatchEvent(event),defaultPrevented:event.defaultPrevented};
});
state.once = capture(()=>{
  const target=new EventTarget();let hits=0;const event=new CustomEvent("once",{detail:{}});
  target.addEventListener("once",()=>hits++,{once:true});
  const first=target.dispatchEvent(event);
  const second=target.dispatchEvent(event);
  return {hits,first,second,target:event.target===target,currentTarget:event.currentTarget};
});
state.targets = capture(()=>{
  const first=new EventTarget();const second=new EventTarget();const event=new CustomEvent("shared",{detail:{}});
  const out=[];
  first.addEventListener("shared",e=>out.push({targetFirst:e.target===first,current:e.currentTarget===first}));
  second.addEventListener("shared",e=>out.push({targetSecond:e.target===second,current:e.currentTarget===second}));
  const a=first.dispatchEvent(event);const b=second.dispatchEvent(event);
  return {out,a,b,target:event.target===second,currentTarget:event.currentTarget};
});
state.stopImmediate = capture(()=>{
  const target=new EventTarget();const log=[];
  target.addEventListener("stop",e=>{log.push(e.detail);e.stopImmediatePropagation();});
  target.addEventListener("stop",e=>log.push("second"));
  const result=target.dispatchEvent(new CustomEvent("stop",{detail:"first"}));
  return {log,result};
});
state.subclass = capture(()=>{
  class Custom extends CustomEvent {
    constructor(detail){super("sub",{detail,bubbles:true,cancelable:true});this.marker="sub";}
  }
  const payload={n:2};const event=new Custom(payload);
  const target=new EventTarget();let seen=null;
  target.addEventListener("sub",e=>{seen={same:e===event,detailSame:e.detail===payload,bubbles:e.bubbles,cancelable:e.cancelable,marker:e.marker,currentTargetEvent:e.currentTarget===target};});
  const result=target.dispatchEvent(event);
  return {result,seen,instanceofCustom:event instanceof Custom,instanceofCustomEvent:event instanceof CustomEvent,instanceofEvent:event instanceof Event,tag:Object.prototype.toString.call(event),detailSame:event.detail===payload};
});
state.subclassDefaults = capture(()=>{
  class Custom extends CustomEvent {}
  const e=new Custom();
  return {detail:e.detail,type:e.type};
});
state.initEvent = capture(()=>{
  const e=new CustomEvent("before",{detail:{keep:true}});e.initEvent("after",true,true);
  return {type:e.type,bubbles:e.bubbles,cancelable:e.cancelable,detail:e.detail};
});
state.messageEventUnchanged = capture(()=>{
  const e=new MessageEvent("message",{data:"d",origin:"o",lastEventId:"l"});
  return {data:e.data,origin:e.origin,lastEventId:e.lastEventId,source:e.source,ports:e.ports,detail:Object.getOwnPropertyDescriptor(MessageEvent.prototype,"detail")===undefined};
});
const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.equal(ref.constructorShape.value.extendsEvent,true);
  assert.equal(ref.defaults.value.detail,null);
  assert.equal(ref.falseDetail.value.isFalse,true);
  assert.equal(ref.payloadIdentity.value.same,true);
  assert.equal(ref.invalidNoArg.code,"ERR_MISSING_ARGS");
  assert.equal(ref.invalidOptions.value[0].code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.inspected.ok,true);
  assert.equal(ref.inspected.value.length,16);
  assert.ok(ref.receivers.every((result:{code?:string})=>result.code==="ERR_INVALID_THIS"));
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
