// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-punycode-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const state={};
let seq=0;
const errShape=e=>({
  name:typeof e?.name==='string'?e.name:null,
  code:typeof e?.code==='string'?e.code:null,
  message:typeof e?.message==='string'?e.message:null,
});
const capture=f=>{try{return {ok:true,value:f()};}catch(e){return {ok:false,error:errShape(e)};}};
const ev=(tag,extra)=>state.events.push({seq:seq++,tag,...(extra??{})});
state.events=[];
process.on('warning',w=>{
  state.events.push({seq:seq++,tag:'warning',
    code:typeof w?.code==='string'?w.code:null,
    name:typeof w?.name==='string'?w.name:null,
    message:String(w?.message??'')});
});
ev('start');
seq=state.events.length;

// Public builtin without triggering node: module cache paths.
const punycode=process.getBuiltinModule('punycode');
state.shape={
  keys:Object.keys(punycode).sort(),
  version:punycode.version??null,
  types:Object.fromEntries(
    Object.keys(punycode).sort().map(k=>[k,typeof punycode[k]]))
};
ev('after-getBuiltinModule');

// One-time lazy warning with node: alias.
let depName=null;
try{ depName=process.getBuiltinModule('node:punycode')===punycode?'ok':'distinct'; }
catch(e){ depName=errShape(e).name; }
state.nodeAlias=depName;
ev('after-node-alias');

// Encoding basics.
state.encode={
  'ü':capture(()=>punycode.encode('ü')),
  Goethe:capture(()=>punycode.encode('Goethe')),
  Bücher:capture(()=>punycode.encode('Bücher')),
  japanese:capture(()=>punycode.encode('日本語')),
  astral:capture(()=>punycode.encode('𩸽')),
  long:capture(()=>punycode.encode(
    'Willst du die Blüthe des frühen, die Früchte des späteren Jahres')),
  empty:capture(()=>punycode.encode('')),
  allAscii:capture(()=>punycode.encode('Hello-Another-Way-')),
};

// Decoding basics including astral and RFC 3492 section 7.1 samples.
state.decode={
  tda:capture(()=>punycode.decode('tda')),
  Goethe:capture(()=>punycode.decode('Goethe-')),
  Bcher:capture(()=>punycode.decode('Bcher-kva')),
  japanese:capture(()=>punycode.decode('wgv71a119e')),
  astral:capture(()=>punycode.decode('x73l')),
  long:capture(()=>punycode.decode(
    'Willst du die Blthe des frhen, die Frchte des spteren Jahres-x9e96lkal')),
  rfcA:capture(()=>punycode.decode('egbpdaj6bu4bxfgehfvwxn')),
  rfcC:capture(()=>punycode.decode('Proprostnemluvesky-uyb24dma41a')),
  rfcK:capture(()=>punycode.decode('TisaohkhngthchnitingVit-kjcr8268qyxafd2f1b9g')),
  rfcS:capture(()=>punycode.decode('-> $1.00 <--')),
  emptyHex:capture(()=>punycode.decode('')),
  trailingDash:capture(()=>punycode.decode('abc-')),
};

// Invalid inputs: code, name and message shapes.
state.invalid={
  decodeSpace:capture(()=>punycode.decode(' ')),
  decodeIllegalAscii:capture(()=>punycode.decode('α-')),
  decodeJp:capture(()=>punycode.decode('あ')),
  decodeAlpha:capture(()=>punycode.decode('a')),
  decodeBadSlash:capture(()=>punycode.decode('a/v')),
  decodeHuge:capture(()=>punycode.decode('zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz')),
  encodeNonString:capture(()=>punycode.encode(null)),
  decodeNonString:capture(()=>punycode.decode(undefined)),
  toASCIINonString:capture(()=>punycode.toASCII(42)),
  toUnicodeNonString:capture(()=>punycode.toUnicode({})),
  ucs2EncodeBad:capture(()=>punycode.ucs2.encode([0x110000])),
  ucs2DecodeOdd:capture(()=>punycode.ucs2.decode('abc')),
  ucs2DecodeBadHigh:capture(()=>punycode.ucs2.decode('\uD800')),
  ucs2DecodeBadLow:capture(()=>punycode.ucs2.decode('\uDC00')),
};

// ucs2 helpers with astral and surrogate edge cases.
state.ucs2={
  decodeAscii:capture(()=>punycode.ucs2.decode('a')),
  decodeAstral:capture(()=>punycode.ucs2.decode('\uD834\uDF06')),
  decodeMixed:capture(()=>punycode.ucs2.decode('a\uD834\uDF06b')),
  encodeBmp:capture(()=>punycode.ucs2.encode([0x61])),
  encodeAstral:capture(()=>punycode.ucs2.encode([0x1D306])),
  encodeHigh:capture(()=>punycode.ucs2.encode([0xD800])),
  encodeHighTail:capture(()=>punycode.ucs2.encode([0xD800,0x61,0x62])),
  encodeLow:capture(()=>punycode.ucs2.encode([0xDC00])),
  encodeLowTail:capture(()=>punycode.ucs2.encode([0xDC00,0x61,0x62])),
};

// toASCII / toUnicode including email local parts.
state.toASCIIToUnicode={
  bucher:capture(()=>punycode.toASCII('Bücher')),
  japanese:capture(()=>punycode.toASCII('日本語')),
  mixed:capture(()=>punycode.toASCII('mañana.com')),
  asciiOnly:capture(()=>punycode.toASCII('example.com')),
  alreadyPuny:capture(()=>punycode.toASCII('xn--wgv71a119e')),
  separators:capture(()=>punycode.toASCII('bücher.example.com')),
  unicodeDot:capture(()=>punycode.toASCII('bücher。example。com')),
  backToUnicode:capture(()=>punycode.toUnicode('xn--wgv71a119e')),
  unicodeLowerCase:capture(()=>punycode.toUnicode('xn--Bcher-kva')),
  unicodeMixed:capture(()=>punycode.toUnicode('xn--wgv71a119e.example.com')),
  plainUnicode:capture(()=>punycode.toUnicode('bücher')),
  empty:capture(()=>punycode.toASCII('')),
};

state.email={
  toASCII:capture(()=>punycode.toASCII('Bücher@日本語.com')),
  toUnicode:capture(()=>punycode.toUnicode('Bücher@xn--wgv71a119e.com')),
  toASCIITwoAt:capture(()=>punycode.toASCII('a@b@日本語.com')),
  toUnicodeTwoAt:capture(()=>punycode.toUnicode('a@b@xn--wgv71a119e.com')),
  toASCIIJsonLike:capture(()=>punycode.toASCII('"quoted@name"@日本語.com')),
};

// Async ordering: warning must be emitted once, before nextTick/immediate callbacks.
ev('sync-end');
process.nextTick(()=>ev('nextTick'));
Promise.resolve().then(()=>ev('microtask1')).then(()=>ev('microtask2'));
setImmediate(()=>{
  ev('immediate');
  process.nextTick(()=>{
    ev('nestedNextTick');
    state.warnings=state.events
      .filter(e=>e.tag==='warning')
      .map(e=>({code:e.code,name:e.name,message:e.message}));
    state.warningCodes=state.warnings.map(w=>w.code);
    state.warningCount=state.warnings.length;
    state.order=state.events.map(e=>e.tag);
    const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
    if(typeof cavettoEmit==='function'){
      cavettoEmit(JSON.stringify([
        ["create",1,"fragment","",""],
        ["create",2,"text","",answer],
        ["insert",1,2,null]
      ]));
    }else{
      console.log("result="+answer);
    }
  });
});`;

function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,2000));
  return JSON.parse(JSON.parse(line).payload);
}

try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),
    [join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);

  assert.deepEqual(ref.warningCodes,["DEP0040"]);
  assert.deepEqual(ref.warningCount,1);
  assert.match(ref.warnings[0].message,
    /The `punycode` module is deprecated\. Please use a userland alternative instead\./);
  assert.equal(ref.warnings[0].name,"DeprecationWarning");
  assert.equal(ref.events[0].tag,"start");

  const warningSeq=ref.events.find((e:{tag:string})=>e.tag==="warning").seq;
  const nextTickSeq=ref.events.find((e:{tag:string})=>e.tag==="nextTick").seq;
  const immediateSeq=ref.events.find((e:{tag:string})=>e.tag==="immediate").seq;
  assert.ok(warningSeq<nextTickSeq,`warning order: ${JSON.stringify(ref.order)}`);
  assert.ok(nextTickSeq<immediateSeq,`callback order: ${JSON.stringify(ref.order)}`);
  assert.deepEqual(ref.shape.keys,Object.keys(ref.shape.types).sort());
  assert.equal(ref.shape.version,"2.1.0");
  assert.equal(ref.nodeAlias,"ok");

  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({
    status:"PASS",
    cases:Object.keys(actual).length,
    warnings:actual.warningCount
  }));
}finally{rmSync(dir,{recursive:true,force:true})}
