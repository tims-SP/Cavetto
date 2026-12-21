// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe]=process.argv;
if(!exe || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-sigint-"));
const probe=join(dir,"entry.cjs");
const here=import.meta.dirname;

const shared=String.raw`
  const util=process.getBuiltinModule("util");
  const sys=process.getBuiltinModule("sys");
  if(util!==sys)throw Error("util!==sys");
  const fn=util.setTraceSigInt;
  const desc=Object.getOwnPropertyDescriptor(util,"setTraceSigInt");
  if(!desc)throw Error("no descriptor");
  if(desc.writable!==true||desc.configurable!==true||desc.enumerable!==true)
    throw Error("bad descriptor");
  if(fn.length!==1||fn.name!=="setTraceSigInt")throw Error("bad length/name");
  for(const seq of [[true,true],[true,false,false],["yes",0,true]]){
    for(const v of seq){
      if(fn(v)!==undefined)throw Error("bad result "+String(v));
    }
    if(util.setTraceSigInt!==fn)throw Error("identity changed");
  }
`;

const mainScript=String.raw`{
  const enabled=ENABLED;
  const mode=MODE;
  const finish=payload=>{
    const text=JSON.stringify(payload);
    if(typeof cavettoEmit==="function")
      cavettoEmit(JSON.stringify([["text",2,text]]));
    else console.log("result="+text);
  };
  const late=setTimeout(()=>{throw Error("late SIGINT")},3000);
  function onSignal(name,number){
    clearTimeout(late);
    finish({status:"PASS",name,number});
  }
  if(mode==="listener")process.once("SIGINT",onSignal);
  ${shared}
  fn(enabled);
  if(mode==="after")process.once("SIGINT",onSignal);
  if(mode==="removed"){
    process.on("SIGINT",onSignal);
    process.removeListener("SIGINT",onSignal);
  }
  setTimeout(()=>{
    if(typeof cavettoEmit==="function"){
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",JSON.stringify({status:"LISTENING",port:1})],["insert",1,2,null]]));
    }else{
      console.log("listening=1");
    }
    if(mode==="listener"||mode==="after"||mode==="idle")return;
    setTimeout(function BusyTraceProbe(){const end=Date.now()+1500;while(Date.now()<end){}},25);
  },10);
}`;

type Outcome={signal:string|null;status:number|null;stderr:string;stdout:string};

function runChild(command:string,args:string[],env:Record<string,string>):Promise<Outcome>{
  return new Promise((resolvePromise,reject)=>{
    const child=spawn(command,args,{cwd:dir,env:{...process.env,...env}});
    let stdout="",stderr="";
    let sent=false;
    const timer=setTimeout(()=>{
      child.kill("SIGKILL");
      reject(new Error("timeout: "+(stderr+stdout).slice(-500)));
    },8000);
    child.stdout.on("data",(d:Buffer)=>{
      stdout+=d.toString();
      if(!sent && stdout.includes("listening=1")){
        sent=true;
        setTimeout(()=>child.kill("SIGINT"),120);
      }
    });
    child.stderr.on("data",(d:Buffer)=>{stderr+=d.toString()});
    child.on("close",(status:number|null,signal:string|null)=>{
      clearTimeout(timer);
      resolvePromise({signal,status,stderr,stdout});
    });
    child.on("error",(e)=>{clearTimeout(timer);reject(e)});
  });
}

try{
  const args=[join(here,"dist/bootstrap.js"),probe,join(dir,"app")];
  const env={BENCH_DENY:"1",BENCH_TRACE_SIGINT:"1",BENCH_REPORT_LISTEN:"1"};
  const cases:[string,boolean][]=[
    ["busy",true],["busy",false],["removed",true],["idle",true],
    ["listener",true],["after",true],["after",false],
  ];
  for(const [mode,enabled] of cases){
    writeFileSync(probe,mainScript.replace("ENABLED",String(enabled)).replace("MODE",JSON.stringify(mode)));
    const pair: Outcome[]=await Promise.all([
      runChild(process.execPath,[probe],env),
      runChild(resolve(exe),args,env),
    ]);
    for(const r of pair){
      const output=r.stderr+r.stdout;
      if(mode==="listener"||mode==="after"){
        assert.equal(r.status,0,output);
        const result=JSON.parse(r.stdout.match(/^result=(.*)$/m)?.[1]??"null");
        assert.deepEqual(result,{status:"PASS",name:"SIGINT",number:2});
        assert.doesNotMatch(r.stderr,/KEYBOARD_INTERRUPT/);
      }else{
        assert.equal(r.signal,"SIGINT",output);
        if(enabled){
          assert.match(r.stderr,/KEYBOARD_INTERRUPT: Script execution was interrupted by .SIGINT./);
          if(mode!=="idle")assert.match(r.stderr,/BusyTraceProbe/);
        }else{
          assert.doesNotMatch(r.stderr,/KEYBOARD_INTERRUPT|BusyTraceProbe/);
        }
      }
    }
  }
  // A shared host must refuse a request without installing process observers.
  writeFileSync(probe,String.raw`
    const snapshot=()=>["newListener","removeListener","SIGINT"].map(k=>process.listenerCount(k));
    const before=snapshot();
    let code;
    try{process.getBuiltinModule("util").setTraceSigInt(true)}catch(e){code=e.code}
    if(code!=="EACCES"||String(before)!==String(snapshot()))throw Error("unexpected signal grant");
    const result=JSON.stringify({status:"PASS"});
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",result],["insert",1,2,null]]));
  `);
  const denied=await runChild(resolve(exe),args,{...env,BENCH_TRACE_SIGINT:"0"});
  assert.equal(denied.status,0,denied.stderr);
  assert.match(denied.stdout,/result=.*PASS/);
  console.log(JSON.stringify({status:"PASS",cases:cases.length,sharedHostDenied:true}));
}finally{
  rmSync(dir,{recursive:true,force:true});
}
