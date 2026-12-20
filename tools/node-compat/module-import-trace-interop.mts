// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {createRequire} from "node:module";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {join,resolve} from "node:path";
import {tmpdir} from "node:os";

const require=createRequire(import.meta.url);
const {build}=require("esbuild");
const config=require("./build.cjs");
const {loaderBuild}=require("./loader-build.cjs");

const exe=process.argv[2] ?? "";
if(!exe || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const here=import.meta.dirname;

const dir=mkdtempSync(join(tmpdir(),"cavetto-import-trace-interop-"));
const outfile=join(dir,"entry.js");

const mainSource=String.raw`(async()=>{
  const dc=require("diagnostics_channel");
  const {pathToFileURL}=require("url");
  const trace=dc.tracingChannel("module.import");
  const events=[];
  let lastEvent, eventCount=0;
  function track(name){
    return (event)=>{
      if(events.length) if(event!==lastEvent) throw new Error("event identity mismatch");
      if(!events.length && event===lastEvent)throw Error("context reused across imports");
      lastEvent=event;
      eventCount++;
      events.push({name,...event});
    };
  }
  const handlers={
    start:track("start"),
    end:track("end"),
    asyncStart:track("asyncStart"),
    asyncEnd:track("asyncEnd"),
    error:track("error"),
  };
  trace.subscribe(handlers);
  const parentURL=pathToFileURL(__filename).href;
  const seen=[];
  async function run(){
    let previous;
    for(let i=0;i<2;i++){
      const url=i?"node:http":"http";
      const pending=import(url);
      if(events.map(e=>e.name).join()!=="start,end")throw Error("unexpected synchronous events");
      const result=await pending;
      if(i && result!==previous)throw Error("namespace not cached");
      previous=result;
      seen.push({kind:"ok",i,identity:result.default===require("node:http"),isObject:typeof result==="object"&&result!==null});
      const expected=[
        {name:"start",parentURL,url},
        {name:"end",parentURL,url},
        {name:"asyncStart",parentURL,url,result},
        {name:"asyncEnd",parentURL,url,result},
      ];
      const slice=events.splice(0);
      if(slice.length!==expected.length) throw new Error("unexpected http event count "+slice.length);
      for(let j=0;j<expected.length;j++){
        const a=slice[j],b=expected[j];
        if(a.name!==b.name||a.parentURL!==b.parentURL||a.url!==b.url) throw new Error("http event mismatch at "+j+" vs "+parentURL+": "+JSON.stringify({name:a.name,parentURL:a.parentURL,url:a.url}));
        if(a.name==="asyncStart"||a.name==="asyncEnd") if(a.result!==b.result) throw new Error("http result identity mismatch at "+j);
        if(a.error!==undefined) throw new Error("unexpected http error event");
      }
    }
    for(let i=0;i<2;i++){
      let error;
      try{await import("does-not-exist");}catch(e){error=e;}
      if(!error) throw new Error("expected rejection");
      seen.push({kind:"error",i,code:error.code,name:error.name});
      const expected=[
        {name:"start",parentURL,url:"does-not-exist"},
        {name:"end",parentURL,url:"does-not-exist"},
        {name:"error",parentURL,url:"does-not-exist",error},
        {name:"asyncStart",parentURL,url:"does-not-exist",error},
        {name:"asyncEnd",parentURL,url:"does-not-exist",error},
      ];
      const slice=events.splice(0);
      if(slice.length!==expected.length) throw new Error("unexpected error event count "+slice.length);
      for(let j=0;j<expected.length;j++){
        const a=slice[j],b=expected[j];
        if(a.name!==b.name||a.parentURL!==b.parentURL||a.url!==b.url) throw new Error("error event mismatch at "+j+": "+JSON.stringify({name:a.name,parentURL:a.parentURL,url:a.url}));
        if(j>=2) if(a.error!==b.error) throw new Error("error identity mismatch at "+j);
        if(j<2&&a.error!==undefined) throw new Error("unexpected error field at "+j);
      }
    }
    trace.unsubscribe(handlers);
    const before=events.length;
    await import("node:http");
    await import("does-not-exist").catch(()=>{});
    await new Promise(r=>setImmediate(r));
    if(events.length!==before) throw new Error("events observed after unsubscribe");
    return {status:"PASS",seen,eventCount,unsubscribed:true};
  }
  const value=await run();
  emit(value);
})().catch(error=>{emit({status:"FAIL",message:String(error)+" "+String(error&&error.stack||error)});});`;

function parseResult(stdout:string,r:ReturnType<typeof spawnSync>,label:string):unknown {
  const output=stdout.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0 && output,`${label}: ${r.error?.message??(stdout+String(r.stderr)).slice(0,1250)}`);
  return JSON.parse(output);
}

try {
  writeFileSync(join(dir,"main.cjs"),mainSource);

  const {workers,plugin,factoryPlugin}=await loaderBuild([],dir);
  const banner={js:"// cavetto-workers "+JSON.stringify(workers).replaceAll("\u2028","\\u2028").replaceAll("\u2029","\\u2029")+"\nglobalThis.emit=value=>cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify(value)],['insert',1,2,null]]));"};
  await build({...config.base,entryPoints:[resolve(join(dir,"main.cjs"))],plugins:[plugin,config.app],define:{__filename:JSON.stringify("/app/main.cjs")},banner,outfile});

  const reference=spawnSync(process.execPath,["-e",`globalThis.emit=value=>console.log("result="+JSON.stringify(value));require(${JSON.stringify(join(dir,"main.cjs"))});`],{encoding:"utf8",timeout:10000,env:{...process.env,BENCH_DENY:"1"}});
  const referenceObservation=parseResult(reference.stdout??"",reference,"node");

  const actual=spawnSync(resolve(exe),[join(here,"dist/bootstrap.js"),outfile,join(dir,"state")],{encoding:"utf8",timeout:10000,env:{...process.env,BENCH_DENY:"1"}});
  const actualObservation=parseResult(actual.stdout??"",actual,"guest");

  assert.deepEqual(referenceObservation,{
    status:"PASS",
    seen:[
      {kind:"ok",i:0,identity:true,isObject:true},
      {kind:"ok",i:1,identity:true,isObject:true},
      {kind:"error",i:0,code:"ERR_MODULE_NOT_FOUND",name:"Error"},
      {kind:"error",i:1,code:"ERR_MODULE_NOT_FOUND",name:"Error"},
    ],
    eventCount:18,
    unsubscribed:true,
  });
  assert.deepEqual(actualObservation,referenceObservation);

  // Reuse the probe through a registered CommonJS main, which is bundled
  // separately from the application and needs the same loader transform.
  const saved=process.cwd();
  let main;
  try{
    process.chdir(dir);
    main=await config.mainBanner(["./main.cjs"],factoryPlugin);
  } finally {process.chdir(saved)}
  const launch=join(dir,"launch.js");
  writeFileSync(launch,banner.js+"\n"+main+'\nprocess.getBuiltinModule("module").runMain(process.cwd()+"/main.cjs");');
  const packaged=spawnSync(resolve(exe),[join(here,"dist/bootstrap.js"),launch,join(dir,"main-state")],
    {encoding:"utf8",timeout:10000,env:{...process.env,BENCH_DENY:"1"}});
  assert.deepEqual(parseResult(packaged.stdout??"",packaged,"main"),referenceObservation);
  console.log(JSON.stringify(actualObservation));
} finally {
  rmSync(dir,{recursive:true,force:true});
}
