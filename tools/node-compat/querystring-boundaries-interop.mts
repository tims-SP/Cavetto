// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-querystring-boundaries-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const state={};
const qs=process.getBuiltinModule('querystring');
const errShape=e=>({name:e?.name??null,code:e?.code??null});
const capture=f=>{try{return {ok:true,value:f()};}catch(e){return {ok:false,error:errShape(e)};}};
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
  if(typeof v==='object')return {kind:'object',proto:Object.getPrototypeOf(v)===null?'null':Array.isArray(v)?'array':'object',
    keys:Object.keys(v).sort().map(k=>({k,d:desc(v[k])}))};
  return {kind:typeof v};
};
state.separators={
  overlapEq:capture(()=>qs.parse('a==b==c')),
  onlyEq:capture(()=>qs.parse('==')),
  singleEq:capture(()=>qs.parse('=')),
  overlapColon:capture(()=>qs.parse('a::b::c','::',':')),
  onlyColon:capture(()=>qs.parse('::','::',':')),
  singleSep:capture(()=>qs.parse(':','::',':')),
  overlapEqStringify:capture(()=>qs.stringify({a:'b',c:'d'},'==','==')),
  partialPrefix1:capture(()=>qs.parse('aaab=cc','aab','=')),
  partialPrefix2:capture(()=>qs.parse('aaab=cc','aa','=')),
  partialPrefix3:capture(()=>qs.parse('aaaab=cc','aa','=')),
  partialSepEnd:capture(()=>qs.parse('a=&b=','ab','=')),
  plusInSep:capture(()=>qs.parse('a+1+b+2','+','=')),
  plusInSepStringify:capture(()=>qs.stringify({a:'b'},'+','=')),
  multiByteSep:capture(()=>qs.parse('a\u00e9b\u00e9c','\u00e9','=')),
  multiByteEq:capture(()=>qs.parse('a\u00e9=b\u00e9c','\u00e9','\u00e9')),
  multiByteSurrogate:capture(()=>qs.parse('a\ud83d\ude00b','\ud83d\ude00','=')),
  emptySep:capture(()=>qs.parse('a=b',undefined,undefined)),
};

// Overlap/partial prefix detail with decode call counting.
state.separatorCalls=capture(()=>{
  const calls=[];
  const out=qs.parse('a==b==c',undefined,undefined,{decodeURIComponent(v){calls.push(v);return v;}});
  return {calls,out:desc(out)};
});

// Null prototype keys.
state.protoKeys=capture(()=>{
  const parsed=qs.parse('__proto__=x&constructor=y&toString=z&hasOwnProperty=w');
  return {
    parsed:desc(parsed),
    protoIsNull:Object.getPrototypeOf(parsed)===null,
    ownProto:Object.prototype.hasOwnProperty.call(parsed,'__proto__'),
    hasConstructor:Object.prototype.hasOwnProperty.call(parsed,'constructor'),
    hasToString:Object.prototype.hasOwnProperty.call(parsed,'toString'),
    hasOwnProperty:Object.prototype.hasOwnProperty.call(parsed,'hasOwnProperty'),
  };
});

// Decoder returning non-string objects.
state.decoderObjects=capture(()=>{
  const calls=[];
  const values=[];
  const makePopObj=()=>{const o={pop(){throw Error('pop called');}};return o;};
  const decoder=kind=>{
    calls.push(kind);
    if(kind==='pop')return makePopObj();
    if(kind==='array')return ['x','y'];
    if(kind==='undefined')return undefined;
    return kind;
  };
  const sampleKeys=['p','q','r','s'];
  const map={p:'pop',q:'array',r:'undefined',s:'dup'};
  const input='p=p&q=q&r=r&s=s&s=s';
  const out=qs.parse(input,undefined,undefined,{decodeURIComponent:v=>decoder(map[v]??v)});
  return {calls,out:desc(out)};
});

// Decoder duplicate handling.
state.decoderDuplicates=capture(()=>{
  const out=qs.parse('k=1&k=2&k=3',undefined,undefined,{decodeURIComponent:v=>v});
  return desc(out);
});

// Runtime override of qs.escape / qs.unescape counting calls.
state.runtimeOverrideParse=capture(()=>{
  const original=qs.unescape;
  const calls=[];
  qs.unescape=v=>{calls.push(['unescape',v]);return '<'+v+'>';};
  try{
    const out=qs.parse('a%20b+c=d+e%2Ff');
    return {calls,out:desc(out)};
  }finally{qs.unescape=original;}
});
state.runtimeOverrideStringify=capture(()=>{
  const original=qs.escape;
  const calls=[];
  qs.escape=v=>{calls.push(['escape',v]);return '<'+v+'>';};
  try{
    const out=qs.stringify({a:'x y',b:['p+q','r%20s']});
    return {calls,out:desc(out)};
  }finally{qs.escape=original;}
});

// Overrides via options instead of runtime (decodeURIComponent/encodeURIComponent).
state.optionOverrideCounts=capture(()=>{
  const decCalls=[];
  const encCalls=[];
  const parsed=qs.parse('a%20b+c=d+e%2Ff&f=g',undefined,undefined,{
    decodeURIComponent(v){decCalls.push(v);return '['+v+']';}
  });
  const stringified=qs.stringify({a:'x y',b:['p+q','r%20s']},undefined,undefined,{
    encodeURIComponent(v){encCalls.push(v);return '<'+v+'>';}
  });
  return {decCalls,parsed:desc(parsed),encCalls,stringified};
});

// Getter side effects: key getter runs before value getter.
state.getterOrder=capture(()=>{
  const calls=[];
  const obj={
    get a(){calls.push('get a');return 'va';},
    get b(){calls.push('get b');return ['vb1','vb2'];},
    get c(){calls.push('get c');return undefined;},
  };
  const out=qs.stringify(obj);
  return {calls,out};
});

// Getter returning array where key getter itself has side effects per element.
state.getterArrayOrder=capture(()=>{
  const calls=[];
  const arr=['e1','e2'];
  Object.defineProperty(arr,'1',{get(){calls.push('get index1');return 'e2';},enumerable:true,configurable:true});
  const obj={
    get key(){calls.push('get key');return arr;},
  };
  const out=qs.stringify(obj);
  return {calls,out};
});

// Sparse arrays unrelated to other properties.
state.sparseArrays=capture(()=>{
  const sparse=[];
  sparse[2]='c';
  sparse[5]='f';
  const input={a:sparse,b:'b'};
  const out=qs.stringify(input);
  const empty=qs.stringify({a:[]});
  const holesOnly=qs.stringify({a:[, ,]});
  const parsedSparse=qs.parse(out);
  return {out,empty,holesOnly,parsedSparse:desc(parsedSparse)};
});

// Sparse array with undefined at explicit index.
state.sparseUndefined=capture(()=>{
  const arr=['0',undefined,'2'];
  delete arr[1];
  arr[3]=undefined;
  const out=qs.stringify({a:arr});
  return {out};
});

// Sparse array parsing into duplicates (querystring repeats).
state.parseDuplicatesIntoArray=capture(()=>{
  const out=qs.parse('a=1&a=&a=3');
  return desc(out);
});

// Symbol/undefined/boolean/number keys and values.
state.miscCoercion=capture(()=>{
  const out=qs.stringify({a:undefined,b:null,c:false,d:0,e:''});
  const parsed=qs.parse('a=&b&c=0&d=false&e=');
  return {out,parsed:desc(parsed)};
});

// BigInt coercion error captured as name/code only.
state.bigintError=capture(()=>qs.stringify({a:1n,keep:'x'}));
state.symbolError=capture(()=>qs.stringify({a:Symbol('s')}));
state.objectStringError=capture(()=>qs.stringify({a:Object.create(null)}));

// Input coercion errors.
state.inputCoercion={
  parseNumber:capture(()=>qs.parse(123)),
  parseNull:capture(()=>qs.parse(null)),
  parseUndefined:capture(()=>qs.parse(undefined)),
  stringifyNumber:capture(()=>qs.stringify(123)),
  stringifyString:capture(()=>qs.stringify('abc')),
  stringifyNull:capture(()=>qs.stringify(null)),
  stringifyUndefined:capture(()=>qs.stringify(undefined)),
};

// escape/unescape boundaries.
state.escapeBoundaries={
  plus:capture(()=>qs.escape('a+b')),
  percent:capture(()=>qs.escape('a%20b')),
  amp:capture(()=>qs.escape('a&b=c')),
  sep:capture(()=>qs.escape('a;b:c')),
  loneHigh:capture(()=>qs.escape('\ud800')),
  pair:capture(()=>qs.escape('\ud83d\ude00')),
};
state.unescapeBoundaries={
  plus:capture(()=>qs.unescape('a+b')),
  doublePlus:capture(()=>qs.unescape('a++b')),
  malformed:capture(()=>qs.unescape('%E0%A4%A')),
  invalid:capture(()=>qs.unescape('%ZZ')),
  trailingPercent:capture(()=>qs.unescape('abc%')),
  percentPlus:capture(()=>qs.unescape('%2B')),
  percentPercent:capture(()=>qs.unescape('%%20')),
};

// parse/stringify aliases.
state.aliases={
  decodeSame:qs.decode===qs.parse,
  encodeSame:qs.encode===qs.stringify,
};

// Round-trip stability.
state.roundTrip=capture(()=>{
  const src='a=1&a=2&b=x+y&c=%E2%98%83&__proto__=z';
  const parsed=qs.parse(src);
  return {parsed:desc(parsed),stringified:qs.stringify(parsed)};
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
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(ref.getterOrder.value.calls,["get a","get b","get c"]);
  assert.equal(ref.aliases.decodeSame,true);
  assert.equal(ref.aliases.encodeSame,true);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
