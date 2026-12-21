// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-querystring-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const state={};
const qs=process.getBuiltinModule('querystring');
const errShape=e=>({name:e?.name??null,code:e?.code??null,message:String(e?.message??'')});
const capture=f=>{try{return {ok:true,value:f()};}catch(e){return {ok:false,error:errShape(e)};}};
const protoName=v=>v===null?'null':Array.isArray(v)?'array':typeof v;
const desc=v=>{
  if(v===undefined)return {kind:'undefined'};
  if(v===null)return {kind:'null'};
  if(Array.isArray(v))return {kind:'array',items:v.map(desc)};
  if(typeof v==='string')return {kind:'string',value:v};
  if(typeof v==='number')return {kind:'number',value:Number.isFinite(v)?v:String(v)};
  if(typeof v==='boolean')return {kind:'boolean',value:v};
  if(typeof v==='bigint')return {kind:'bigint',value:String(v)};
  if(typeof v==='symbol')return {kind:'symbol'};
  if(typeof v==='function')return {kind:'function'};
  if(typeof v==='object')return {kind:'object',proto:protoName(Object.getPrototypeOf(v)),keys:Object.keys(v).sort().map(k=>({k,d:desc(v[k])}))};
  return {kind:typeof v};
};
state.escape={
  ascii:capture(()=>qs.escape('abc123-_.!~*\'()')),
  reserved:capture(()=>qs.escape('a b&c=d+e/f?g#h')),
  utf8:capture(()=>qs.escape('héllo☃')),
  empty:capture(()=>qs.escape('')),
  number:capture(()=>qs.escape(123)),
  bool:capture(()=>qs.escape(true)),
  null:capture(()=>qs.escape(null)),
  undefined:capture(()=>qs.escape(undefined)),
  object:capture(()=>qs.escape({toString(){return 'obj x';}})),
  symbol:capture(()=>qs.escape(Symbol('s'))),
  bigint:capture(()=>qs.escape(123n)),
  loneHigh:capture(()=>qs.escape('\ud800')),
  loneLow:capture(()=>qs.escape('\udc00')),
  pair:capture(()=>qs.escape('\ud83d\ude00')),
  reversedPair:capture(()=>qs.escape('\ude00\ud83d')),
  trailingHigh:capture(()=>qs.escape('a\ud800')),
  customPrimitive:capture(()=>qs.escape({[Symbol.toPrimitive](hint){return hint+'+x';}})),
  customValue:capture(()=>qs.escape({toString(){return {};},valueOf(){return 'a b';}})),
  customThrow:capture(()=>qs.escape({toString(){throw Error('coercion');}})),
  nullProto:capture(()=>qs.escape(Object.create(null))),
  array:capture(()=>qs.escape(['a','b'])),
};
state.unescape={
  plain:capture(()=>qs.unescape('abc')),
  percent:capture(()=>qs.unescape('a%20b%2Fc')),
  plus:capture(()=>qs.unescape('a+b')),
  malformed:capture(()=>qs.unescape('%E0%A4%A')),
  invalidPercent:capture(()=>qs.unescape('%ZZ')),
  trailingPercent:capture(()=>qs.unescape('abc%')),
  multibyte:capture(()=>qs.unescape('%E2%98%83')),
  empty:capture(()=>qs.unescape('')),
  nullByte:capture(()=>qs.unescape('%00')),
  mixedCase:capture(()=>qs.unescape('%2a%2A')),
};
state.unescapeBuffer={
  spaces:capture(()=>Array.from(qs.unescapeBuffer('a+b c%20d'))),
  plusRaw:capture(()=>Array.from(qs.unescapeBuffer('a+b',false))),
  malformed:capture(()=>Array.from(qs.unescapeBuffer('%E0%A4%A'))),
  empty:capture(()=>Array.from(qs.unescapeBuffer(''))),
  nullByte:capture(()=>Array.from(qs.unescapeBuffer('%00'))),
};
state.parse={
  basic:capture(()=>qs.parse('a=1&b=2')),
  protoSafe:capture(()=>{const o=qs.parse('__proto__=x&constructor=y');return {proto:Object.getPrototypeOf(o)===null,keys:Object.keys(o).sort()};}),
  repeated:capture(()=>qs.parse('a=1&a=2&a=3')),
  plusSpace:capture(()=>qs.parse('a+b=c+d')),
  noEq:capture(()=>qs.parse('a&b')),
  multiEq:capture(()=>qs.parse('a=b=c')),
  emptyFields:capture(()=>qs.parse('&&a=1&&b=&')),
  customSepEq:capture(()=>qs.parse('a:1;b:2',';',':')),
  maxKeys:capture(()=>qs.parse('a=1&b=2&c=3&d=4',undefined,undefined,{maxKeys:2})),
  maxKeysZero:capture(()=>qs.parse('a=1&b=2',undefined,undefined,{maxKeys:0})),
  maxKeysRepeated:capture(()=>qs.parse('a=1&a=2&b=3&c=4',undefined,undefined,{maxKeys:2})),
  maxKeysFractional:capture(()=>qs.parse('a=1&b=2&c=3',undefined,undefined,{maxKeys:1.5})),
  maxKeysNonfinite:capture(()=>qs.parse('a=1&b=2',undefined,undefined,{maxKeys:Infinity})),
  nullOpts:capture(()=>qs.parse('a=1',undefined,undefined,null)),
  nonFunctionDecode:capture(()=>qs.parse('a=1',undefined,undefined,{decodeURIComponent:'nope'})),
  decodeOrder:capture(()=>{
    const calls=[];
    const out=qs.parse('a+b=c+d',undefined,undefined,{decodeURIComponent(v){calls.push(v);return '['+v+']';}});
    return {calls,out};
  }),
  throwingDecode:capture(()=>qs.parse('a=%ZZ',undefined,undefined,{decodeURIComponent(){throw Error('boom');}})),
  decodeReference:capture(()=>{
    const calls=[];
    let receiver=null;
    const opts={decodeURIComponent:function(v){receiver=this;calls.push({v,t:this===opts?'opts':this===undefined?'undefined':typeof this});return v;}};
    const out=qs.parse('a=1&b=2',undefined,undefined,opts);
    return {calls,receiverIsGlobal:receiver===globalThis,out};
  }),
  decodeThrowFallback:capture(()=>qs.parse('a=%ZZ&b=x+y',undefined,undefined,{decodeURIComponent(){throw Error('boom');}})),
  decodeFallbackIdentity:capture(()=>{
    const calls=[];
    const out=qs.parse('a=x%20y&b=%E2%98%83',undefined,undefined,{decodeURIComponent(v){calls.push(v);throw Error('boom');}});
    return {calls,out};
  }),
  decodeNonStringReturn:capture(()=>qs.parse('a=1',undefined,undefined,{decodeURIComponent(){return 123;}})),
  decodeUndefinedReturn:capture(()=>qs.parse('a=1',undefined,undefined,{decodeURIComponent(){return undefined;}})),
  nonString:capture(()=>qs.parse(123)),
  nullInput:capture(()=>qs.parse(null)),
  undefinedInput:capture(()=>qs.parse(undefined)),
  emptyInput:capture(()=>qs.parse('')),
  bufferInput:capture(()=>qs.parse(Buffer.from('a=1&b=2'))),
  separatorMultichar:capture(()=>qs.parse('a::1;b::2','::','::')),
  separatorUnicode:capture(()=>qs.parse('a=1\u2028b=2',undefined,'\u2028')),
};
state.stringify={
  basic:capture(()=>qs.stringify({a:'1',b:'2'})),
  spaces:capture(()=>qs.stringify({a:'x y',b:'p+q'})),
  array:capture(()=>qs.stringify({a:['1','2']})),
  emptyArray:capture(()=>qs.stringify({a:[]})),
  number:capture(()=>qs.stringify({a:123,b:1.5})),
  nan:capture(()=>qs.stringify({a:NaN,b:Infinity,c:-Infinity})),
  bool:capture(()=>qs.stringify({a:true,b:false})),
  nullish:capture(()=>qs.stringify({a:null,b:undefined})),
  bigint:capture(()=>qs.stringify({a:123n})),
  symbol:capture(()=>qs.stringify({a:Symbol('s')})),
  object:capture(()=>qs.stringify({a:{}})),
  customSepEq:capture(()=>qs.stringify({a:'1',b:'2'},';',':')),
  nullOpts:capture(()=>qs.stringify({a:'1'},undefined,undefined,null)),
  nonFunctionEncode:capture(()=>qs.stringify({a:'1'},undefined,undefined,{encodeURIComponent:1})),
  encodeOrder:capture(()=>{
    const calls=[];
    const out=qs.stringify({a:'x',b:['y','z']},undefined,undefined,{encodeURIComponent(v){calls.push(v);return '<'+v+'>';}});
    return {calls,out};
  }),
  throwingEncode:capture(()=>qs.stringify({a:'1'},undefined,undefined,{encodeURIComponent(){throw Error('bang');}})),
  encodeThrowFallback:capture(()=>qs.stringify({a:'x y',b:'p+q'},undefined,undefined,{encodeURIComponent(){throw Error('bang');}})),
  encodeReceiver:capture(()=>{
    const calls=[];
    let receiver=null;
    const opts={encodeURIComponent:function(v){receiver=this;calls.push({v,t:this===opts?'opts':this===undefined?'undefined':typeof this});return v;}};
    const out=qs.stringify({a:'1',b:'2'},undefined,undefined,opts);
    return {calls,receiverIsGlobal:receiver===globalThis,out};
  }),
  encodeNonStringReturn:capture(()=>qs.stringify({a:'1'},undefined,undefined,{encodeURIComponent(){return 123;}})),
  encodeUndefinedReturn:capture(()=>qs.stringify({a:'1'},undefined,undefined,{encodeURIComponent(){return undefined;}})),
  nonObject:capture(()=>qs.stringify('abc')),
  nullInput:capture(()=>qs.stringify(null)),
  undefinedInput:capture(()=>qs.stringify(undefined)),
  emptyObject:capture(()=>qs.stringify({})),
  separatorMultichar:capture(()=>qs.stringify({a:'1',b:'2'},'::','::')),
  separatorUnicode:capture(()=>qs.stringify({a:'1',b:'2'},undefined,'\u2028')),
  nullProtoObject:capture(()=>{const o=Object.create(null);o.a='1';o.b='2';return qs.stringify(o);}),
};
state.fields=capture(()=>{
 const calls=[];
 const decodeURIComponent=v=>{calls.push(v); if(v==='bad')throw Error('bad'); return v==='1'?1:v};
 const encoded=qs.parse('a=1&a=2&x+y=bad&=v&empty=',undefined,undefined,{decodeURIComponent});
 const limited=qs.parse('a=1&&b=2',undefined,undefined,{maxKeys:2});
 return {calls,encoded,limited};
});
state.order=capture(()=>{
  const calls=[];
  const obj={get key(){calls.push("get");return [1,2]},empty:[]};
  const out=qs.stringify(obj,undefined,undefined,{encodeURIComponent(x){calls.push(x);return x}});
  return {out,calls};
});
state.limits=capture(()=>[null,1,1.5,0,-1,Infinity,-Infinity,NaN].map(maxKeys=>qs.parse("&&a=1&b=2",undefined,undefined,{maxKeys})));
state.separator=capture(()=>[qs.parse("a1b1c",1,2),qs.stringify({a:"b",c:"d"},1,2)]);
state.aliases={
  decodeSame:qs.decode===qs.parse,
  encodeSame:qs.encode===qs.stringify,
  decodeBehavior:capture(()=>qs.decode('a=1&a=2')),
  encodeBehavior:capture(()=>qs.encode({a:'x y'})),
};
state.roundTrip=capture(()=>{
  const src='a=1&a=2&b=x+y&c=%E2%98%83';
  return qs.stringify(qs.parse(src));
});
state.throwFallback=capture(()=>{
  const d=qs.parse('a=%ZZ&b=2',undefined,undefined,{decodeURIComponent(){throw Error('d');}});
  const e=qs.stringify({a:'x y',b:'2'},undefined,undefined,{encodeURIComponent(){throw Error('e');}});
  return {d,e};
});
function finish(){
  const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
  if(typeof cavettoEmit==='function'){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
}
finish();`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{[^\r\n]*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(ref.order.value.calls,["get","key","1","2","empty"]);
  assert.equal(ref.aliases.decodeSame,true);
  assert.equal(ref.aliases.encodeSame,true);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
