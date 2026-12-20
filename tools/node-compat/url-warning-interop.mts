// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-url-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const state={};
let seq=0;
const url=process.getBuiltinModule('url');
const errShape=e=>({name:e?.name??null,code:e?.code??null,input:e?.input??null});
const capture=f=>{try{return {ok:true,value:f()};}catch(e){return {ok:false,error:errShape(e)};}};
const urlFields=u=>u===null?null:{href:u.href,protocol:u.protocol,host:u.host,port:u.port,pathname:u.pathname,auth:u.auth??null};
state.events=[];
process.on('warning',w=>{
  state.events.push({seq:seq++,tag:'warning',code:w.code??null,name:w.name??null,message:String(w.message??'')});
});
state.events.push({seq:seq++,tag:'start'});
state.parseFoo=[capture(()=>urlFields(url.parse('foo'))),capture(()=>urlFields(url.parse('foo')))];
state.parseInvalid=[
  capture(()=>urlFields(url.parse('https://evil.com:.example.com'))),
  capture(()=>urlFields(url.parse('git+ssh://git@github.com:npm/npm'))),
];
state.nonString=[
  capture(()=>url.parse(null)),
  capture(()=>url.parse(undefined)),
  capture(()=>url.parse(123)),
  capture(()=>url.parse({})),
  capture(()=>url.parse(['https://example.com'])),
];
state.idna=['℀','＠','\u00ad'].map(ch=>capture(()=>url.parse("http://"+ch+"/bad.com/")));
state.hostBrackets=capture(()=>url.parse('http://[127.0.0.1\u0000c8763]:8000/'));
state.uri=capture(()=>url.parse('http://%E0%A4%A@fail'));
state.events.push({seq:seq++,tag:'end'});
process.nextTick(()=>state.events.push({seq:seq++,tag:'nextTick'}));
setImmediate(()=>{
  process.nextTick(()=>{
    state.warningCodes=state.events.filter(e=>e.tag==='warning').map(e=>e.code);
    const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
    if(typeof cavettoEmit==='function'){
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
    }else console.log("result="+answer);
  });
});`;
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
  assert.deepEqual(ref.warningCodes.slice().sort(),["DEP0169","DEP0170"]);
  assert.equal(ref.events[0].tag,"start");
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
