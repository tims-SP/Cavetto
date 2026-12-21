// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");

// Generate ALL NFKD codepoints in control Node by normalizing ONCE each,
// filtering exactly as upstream. Inject the same literal list into both runtimes.
const badIDNA=(()=>{
  const BAD_CHARS='#%/:?@[\\]^|';
  const out=[];
  for(let i=0x80;i<0x110000;i++){
    const cp=String.fromCodePoint(i);
    const nfkd=cp.normalize('NFKD');
    for(const badChar of BAD_CHARS){
      if(nfkd.includes(badChar)){out.push(cp);break;}
    }
  }
  return out;
})();

assert.ok(badIDNA.includes('℀') && badIDNA.includes('＠'));
const dir=mkdtempSync(join(tmpdir(),"cavetto-url-invalid-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const state={};
const urlMod=process.getBuiltinModule('url');
const {parse}=urlMod;

const BAD_IDNA_CHARS=${JSON.stringify(badIDNA)};

const errShape=e=>({
  name:e?.name??null,
  code:e?.code??null,
  input:e?.input?.href ?? (typeof e?.input==='string'?e.input:undefined),
  isURIError: e instanceof URIError,
  hasCodeProp: e!=null && Object.prototype.hasOwnProperty.call(e,'code'),
  message: e?.code===undefined && e?.name==='URIError' ? '(engine)' : String(e?.message??'')
});

const capture=f=>{try{return {ok:true,value:f()};}catch(e){return {ok:false,error:errShape(e)};}};

state.invalidTypes=[
  [undefined,'undefined'],
  [null,'object'],
  [true,'boolean'],
  [false,'boolean'],
  [0.0,'number'],
  [0,'number'],
  [[],'object'],
  [{},'object'],
  [()=>{},'function'],
  [Symbol('foo'),'symbol'],
].map(([val,type])=>({type,result:capture(()=>parse(val))}));

state.malformedAuth=[
  {input:'http://%E0%A4%A@fail',result:capture(()=>parse('http://%E0%A4%A@fail'))},
];

state.nullByte=[
  {input:'http://[127.0.0.1\x00c8763]:8000/',result:capture(()=>parse('http://[127.0.0.1\x00c8763]:8000/'))},
];

state.softHyphen=[
  {input:'http://\u00AD/bad.com/',result:capture(()=>parse('http://\u00AD/bad.com/'))},
];

state.idnaBad=[
  ['\u2100','℀'],
  ['\uFF20','＠'],
].map(([cp,label])=>({label,cp,result:capture(()=>parse('http://fail'+cp+'fail.com/'))}));

state.idnaAll=[];
for(const cp of BAD_IDNA_CHARS){
  const badURL='http://fail'+cp+'fail.com/';
  state.idnaAll.push({cp,badURL,result:capture(()=>parse(badURL))});
}

state.malformedAuthHost=[
  {input:'https://evil.com:.example.com',result:capture(()=>parse('https://evil.com:.example.com'))},
  {input:'git+ssh://git@github.com:npm/npm',result:capture(()=>parse('git+ssh://git@github.com:npm/npm'))},
];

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

  // Strict comparison of name, code, input, and non-engine messages for
  // every invalid-input case. Engine-thrown URIError messages are exempt.
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({
    status:"PASS",
    cases:Object.keys(actual).length,
    badIdnaCount:badIDNA.length,
  }));
}finally{rmSync(dir,{recursive:true,force:true})}
