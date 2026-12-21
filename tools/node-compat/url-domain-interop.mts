// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");

const dir=mkdtempSync(join(tmpdir(),"cavetto-url-domain-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const state={};
const urlMod=process.getBuiltinModule('url');
const {domainToASCII,domainToUnicode}=urlMod;

const errShape=e=>({
  name:e?.name??null,
  code:e?.code??null,
  isTypeError: e instanceof TypeError,
  message: e?.code ? String(e.message) : null
});

const capture=f=>{try{return {ok:true,value:f()};}catch(e){return {ok:false,error:errShape(e)};}};

const cases=[
  ['noargs'],['explicitUndefined',undefined],['null',null],['false',false],['zero',0],
  ['shortIpv4','127.1'],['hexIpv4','0x7f000001'],['octalIpv4','017.0.0.1'],
  ['empty',''],['bracketedIpv6','[::1]'],['ipv6Port','[::1]:8080'],
  ['emptyUser','@host'],['emptyPort','example.com:'],['ipv6Default','[::1]:80'],
  ['scheme','http://example.org'],['encodedSlash','a%2Fb'],
  ['explicit80','example.com:80'],['invalidPort','example.com:99999'],
  ['fragment','example.com#frag'],
  ['path','example.com/path'],
  ['qmark','example.com?x=y'],
  ['atInPath','example.com/a@b'],
  ['atOutPath','user@example.com'],
  ['backslash','example.com\\foo'],
  ['leadingWs',' example.com'],['trailingWs','example.com '],
  ['tab','exa\tmple.com'],['lf','exa\nmple.com'],['cr','exa\rmple.com'],
  ['sharpS','fass.de'],['unicodeSharpS','faß.de'],['punycode','xn--fa-hia.de'],
  ['escapedChar','exa%6Dple.com'],['escapedSep','example%2Ecom'],
  ['invalidPuny','xn--invalid--.com'],['fullwidth','ｅｘａｍｐｌｅ.com'],
  ['trailingDot','example.com.'],['doubleTrailingDot','example.com..'],
  ['invalidAceLabel','xn--abc-.faß.de'],['invalidAceMix','xn--a-.xn--fa-hia'],
  ['uppercaseACE','XN--X'],['aceEmpty','xn--'],['aceSingle','xn--x'],['aceEncodedLabel','%61'],
  ['aceTrailingHyphen','xn--abc-'],['acePercentencoded','xn--%61-'],
  ['fullwidthSeparator','example\u3002com'],['controlSuffix','xn--x.0x7f'],
  ['trailingDotNum','xn--x.1.'],['encodedSlashHost','xn--x.a%2fb'],
  ['encodedNullHost','xn--x.a%00b'],['multipleAce','xn--fa-hia.xn--fa-hia.de'],
  ['malformedPercent','example%2.com'],['badPercentEscape','exa%zzmple.com'],
  ['ipv4SuffixBad','127.0.0.1.5'],['percentControl','%00%01%1f'],
];

state.domain=cases.map(([label,...args])=>({
  label,
  ascii:capture(()=>domainToASCII(...args)),
  unicode:capture(()=>domainToUnicode(...args)),
}));
const hints=[];
const sentinel=new Error("conversion failed");
const throwing={[Symbol.toPrimitive](hint){hints.push(hint);throw sentinel;}};
const convertible={[Symbol.toPrimitive](hint){hints.push(hint);return 'faß.de';}};
state.hooks=[domainToASCII,domainToUnicode].map(fn=>{
  const value=fn(convertible);
  try{fn(throwing);return {value,same:false};}
  catch(e){return {value,same:e===sentinel};}
});
state.hints=hints;
state.primitiveSymbol={
  ascii:capture(()=>domainToASCII(Symbol('x'))),
  unicode:capture(()=>domainToUnicode(Symbol('x'))),
};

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

  for(const key of ["ascii","unicode"]){
    assert.equal(ref.domain[0][key].error.code,"ERR_MISSING_ARGS");
    assert.equal(ref.domain[1][key].value,"undefined");
    assert.equal(ref.domain[4][key].value,"0.0.0.0");
    assert.equal(ref.primitiveSymbol[key].error.isTypeError,true);
  }
  assert.deepEqual(ref.hints,Array(4).fill("string"));
  assert.ok(ref.hooks.every((h:{same:boolean})=>h.same));
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({
    status:"PASS",
    cases:actual.domain.length*2+6,
    domainCases:actual.domain.length,
  }));
}finally{rmSync(dir,{recursive:true,force:true})}
