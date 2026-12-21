// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");

const dir=mkdtempSync(join(tmpdir(),"cavetto-url-http-options-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const state={};
const urlMod=process.getBuiltinModule('url');
const {urlToHttpOptions}=urlMod;

const errShape=e=>({
  name:e?.name??null,
  code:e?.code??null,
  isTypeError: e instanceof TypeError,
  message: e?.code ? String(e.message) : null
});

const capture=f=>{try{return {ok:true,value:f()};}catch(e){return {ok:false,error:errShape(e)};}};

const extra=Symbol("extra");
const enc=result=>{
  if(!result.ok)return result;
  const v=result.value;
  return {keys:Object.keys(v),nullPrototype:Object.getPrototypeOf(v)===null,
    symbol:v[extra], fields:Object.entries(v).map(([k,x])=>[k,
      x===undefined?{undefined:true}:Number.isNaN(x)?{nan:true}:x])};
};

const urlCases=[];
const addUrl=(label,init)=>{
  let u;
  try{u=new URL(init);}catch(e){urlCases.push({label,construct:errShape(e)});return;}
  urlCases.push({label,out:enc(capture(()=>urlToHttpOptions(u)))});
};
addUrl('httpDefault','http://example.com');
addUrl('httpsDefault','https://example.com');
addUrl('userPass','http://user:pass@example.com');
addUrl('userOnly','http://user@example.com');
addUrl('emptyPass','http://user:@example.com');
addUrl('ipv6','http://[::1]:8080/p?q#h');
addUrl('ipv6NoPort','http://[::1]');
addUrl('portNaN','http://example.com:80');
const uNull=new URL('http://example.com');
uNull.port='';
urlCases.push({label:'nullPort',out:enc(capture(()=>urlToHttpOptions(uNull)))});
const uExt=new URL('http://n:p@example.com:81/a?b#c');
uExt.extra='str';uExt[extra]='copied';
urlCases.push({label:'extended',out:enc(capture(()=>urlToHttpOptions(uExt)))});
const uNullFn=new URL('http://example.com');
Object.defineProperty(uNullFn,'extra',{value:null,enumerable:false});
urlCases.push({label:'nullProto',out:enc(capture(()=>urlToHttpOptions(uNullFn)))});

const plainCases=[
  ['empty',{}],
  ['partialUser',{username:'u'}],
  ['partialPass',{password:'p'}],
  ['missingUserPass',{hostname:'example.com',port:80}],
  ['portNaN',{hostname:'x',port:NaN}],
  ['nonNumericPort',{hostname:'x',port:'abc'}],
  ['hostnameClose',{hostname:'x]'}],
  ['hostnameOpen',{hostname:'[abc'}],
  ['falsyPath',{hostname:'x',pathname:0}],
  ['falsySearch',{hostname:'x',search:false}],
  ['explicitNull',{hostname:null,port:null,pathname:null,search:null,username:null,password:null,hash:null}],
  ['allFields',{hostname:'example.com',port:8080,pathname:'/p',search:'?a=b',username:'u',password:'p'}],
  ['noHost',{pathname:'/p'}],
  ['nullOutput',{hostname:'x',__proto__:null}],
];
const ownProto={hostname:'x',port:80};
Object.defineProperty(ownProto,'__proto__',{value:'own',enumerable:true,writable:true});
plainCases.push(['ownProto',ownProto]);

const plainOut=plainCases.map(([label,obj])=>({label,out:enc(capture(()=>urlToHttpOptions(obj)))}));

const badAuthCases=[
  ['malformedEscape',{username:'%',password:''}],
  ['malformedEscape2',{username:'a%zz'}],
];
const badAuthOut=badAuthCases.map(([label,obj])=>({label,out:enc(capture(()=>urlToHttpOptions(obj)))}));

const primitiveCases=[
  ['undefined',undefined],
  ['null',null],
  ['number',42],
  ['boolean',true],
  ['string','http://example.com'],
  ['symbol',Symbol('x')],
  ['function',function(){}],
  ['array',[]],
  ['arrayWithProps',Object.assign([],{hostname:'x',port:80})],
];
const primitiveOut=primitiveCases.map(([label,arg])=>({label,out:enc(capture(()=>urlToHttpOptions(arg)))}));

const getterLog=[];
const getterOrder=new Proxy({hostname:'x',port:80}, {
  get(t,p){getterLog.push('get:'+String(p));return t[p];},
  ownKeys(t){getterLog.push('ownKeys');return Reflect.ownKeys(t);},
  getOwnPropertyDescriptor(t,p){getterLog.push('gopd:'+String(p));return Reflect.getOwnPropertyDescriptor(t,p);},
});
const getterOut=enc(capture(()=>urlToHttpOptions(getterOrder)));

const sentinel=new Error('boom');
const throwLog=[];
const throwingGetter=new Proxy({hostname:'x'},{
  get(t,p){throwLog.push(String(p));if(p==='hostname')throw sentinel;return t[p];},
  ownKeys(t){throwLog.push('ownKeys');return Reflect.ownKeys(t);},
});
let thrownSame=false;
try{urlToHttpOptions(throwingGetter);}catch(e){thrownSame=e===sentinel;}
const throwingCount=throwLog.length;

Object.assign(state,{urlCases,plainOut,badAuthOut,primitiveOut,getterOut,getterLog,thrownSame,throwingCount});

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
  const ref=run(process.execPath,[probe],"/");
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);

  assert.ok(ref.urlCases.every((entry:{out:{nullPrototype:boolean}})=>entry.out.nullPrototype));
  assert.equal(ref.urlCases.find((e:{label:string})=>e.label==="extended").out.symbol,"copied");
  assert.equal(ref.thrownSame,true);
  assert.equal(ref.throwingCount,1);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({
    status:"PASS",
    cases:actual.urlCases.length+actual.plainOut.length+actual.badAuthOut.length+actual.primitiveOut.length+2,
  }));
}finally{rmSync(dir,{recursive:true,force:true})}
