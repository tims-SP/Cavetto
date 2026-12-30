// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-readline-display-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';
const {PassThrough}=process.getBuiltinModule('stream');
const {createInterface}=process.getBuiltinModule('readline');
const ctrlU={ctrl:true,name:'u'};
const state={};
process.env.TERM='xterm';
async function observe(completer,api='readline/promises',close=false) {
  const input=new PassThrough(), output=new PassThrough();
  let out='';
  output.on('data',c=>out+=c);
  const r=process.getBuiltinModule(api).createInterface({input,output,terminal:true,completer});
  input.write('pro\t');
  if(close)r.close();
  await new Promise(resolve=>setImmediate(resolve));
  r.close();
  return [out,r.line];
}
{
  const input=new PassThrough();
  const rl=createInterface({terminal:true,input,prompt:''});
  const tests=[[1,'a'],[2,'ab'],[2,'丁'],[0,'\u0301'],[1,'a\u0301'],[0,'\u20DD'],[2,'a\u20DDb'],[0,'\u200E'],
    [2,'\u{1F1E6}'],[5,'a\u{1F1FA}\u{1F1F8}'],[1,'\u00AD'],[1,'\u093E'],
    [2,'\uFE10'],[2,'\uFE19'],[3,'\u1100\u1161']];
  const columns=[];
  for(const [cursor,string] of tests){
    rl.write(string);
    columns.push(rl.getCursorPos().cols);
    rl.write(null,ctrlU);
  }
  state.position=columns;
  input.end();
}
{
  const iStream=new PassThrough();
  const oStream=new PassThrough();
  const rl=createInterface({
    terminal:true,
    input:iStream,
    output:oStream,
    completer:function(line,cb){cb(null,[['process.stdout','process.stdin','process.stderr'],line]);}
  });
  let output='';
  let afterTab='';
  oStream.on('data',(data)=>{output+=data;});
  oStream.on('end',async()=>{
    state.undefinedColumns={first:afterTab,second:output};
    state.promisesCompleters={
      success:await observe(async line=>[['process.one','process.two'],line]),
      // Use a caller-supplied stack to compare every output byte across engines.
      failure:await observe(async()=>{throw Object.assign(Error('message'),{stack:'Error: message\n    at completer (application.js:1:1)'})}),
      delayed:await observe((line,cb)=>{setImmediate(()=>cb(null,[['process.one'],line]))},'readline'),
      closed:await observe((line,cb)=>{setImmediate(()=>{
        try{cb(null,[['process.one'],line]);state.lateCallback='no error'}
        catch(error){state.lateCallback=[error.name,error.code,error.message]}
      })},'readline',true),
      sync:await observe(line=>[['process.one'],line])
    };
    const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
    if(typeof cavettoEmit==='function'){
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
    }else console.log("result="+answer);
  });
  iStream.write('process.s\t');
  afterTab=output;
  iStream.write('\t');
  iStream.end();
  iStream.resume();
  oStream.end();
}
`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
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
