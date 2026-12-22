import fs from "node:fs/promises";
import path from "node:path";
import vm from "node:vm";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { solidPlugin } from "../app-build.mjs";
const repo=path.resolve(path.dirname(fileURLToPath(import.meta.url)),"../..").replaceAll("\\", "/");
const green=true;
const tmp=await fs.mkdtemp(path.join(process.env.TMPDIR || "/tmp","settings-solid-test-"));
try {
 const entry=tmp+"/entry.js";
 await fs.writeFile(entry,`import '${repo}/apps/settings-solid/main.tsx';import {getRoot,findById,getText} from '${repo}/shared/scene.js';globalThis.__L79={node:id=>{const node=findById(getRoot(),id);return node?{attrs:node.attrs,text:getText(node)}:null;}};`);
 const result=await build({entryPoints:[entry],write:false,bundle:true,platform:"neutral",format:"iife",conditions:["development","browser","module","default"],define:{"process.env.NODE_ENV":'"development"'},plugins:[solidPlugin(false,repo+"/renderers/solid.js")]});
 const code=result.outputFiles[0].text,checks=[];
 for(const field of ['endpoint','environment','telemetry','autoRetry','reset']){
  let state={};const ctx={console,setTimeout,clearTimeout,queueMicrotask,Promise,performance,TextEncoder,Uint8Array,ArrayBuffer,process:{env:{NODE_ENV:'development'}},cavettoEmit:()=>{},__cavettoInspectorPublish:(_module,value)=>{state=value;}};ctx.globalThis=ctx;ctx.self=ctx;vm.createContext(ctx);vm.runInContext(code,ctx);
  const settle=async()=>{await new Promise(r=>setTimeout(r,10));await ctx.__cavettoTick?.();};await settle();const event=async(id,type='click',extra={})=>{assert.ok(ctx.__L79.node(id),id+' exists');ctx.__cavettoDispatchEvent({publicId:id,eventType:type,...extra});await settle();};
  try{
   await event('env-select-trigger');await event('env-select-option-production');assert.equal(state.selectedEnv,'production');assert.match(ctx.__L79.node('env-select-trigger').text,/Production/);
   await event('save-settings-btn');assert.equal(state.saveState,'fault');assert.equal(state.retryCount,1);await event('retry-save-btn');assert.equal(state.saveState,'saved');assert.equal(state.retryCount,2);assert.ok(ctx.__L79.node('saved-toast'));
   if(field==='reset'){
    await event('open-dialog-btn');await event('dialog-cancel-btn');assert.equal(state.selectedEnv,'production');assert.equal(state.saveState,'saved');assert.equal(state.retryCount,2);
    await event('open-dialog-btn');await event('dialog-confirm-btn');assert.equal(state.selectedEnv,'staging','confirmed reset must return to staging');assert.match(ctx.__L79.node('env-select-trigger').text,/Staging/);assert.equal(state.saveState,'idle');assert.equal(state.retryCount,0);assert.equal(ctx.__L79.node('saved-toast'),null);
    await event('save-settings-btn');assert.equal(state.saveState,'fault');assert.equal(state.retryCount,1);await event('retry-save-btn');assert.equal(state.saveState,'saved');assert.equal(state.selectedEnv,'staging');
   }else{
    if(field==='endpoint'){await event('endpoint-input','input',{value:'https://example.com/new'});assert.equal(state.endpoint,'https://example.com/new');}
    if(field==='environment'){await event('env-select-trigger');await event('env-select-option-staging');assert.equal(state.selectedEnv,'staging');}
    if(field==='telemetry'){await event('telemetry-check');assert.equal(state.telemetry,false);assert.equal(ctx.__L79.node('telemetry-check').attrs.checked,false);}
    if(field==='autoRetry'){await event('auto-retry-switch');assert.equal(state.autoRetry,false);assert.equal(ctx.__L79.node('auto-retry-switch').attrs.checked,false);}
    assert.equal(state.saveState,'idle','editing '+field+' invalidates saved state');assert.equal(ctx.__L79.node('saved-toast'),null);assert.equal(state.retryCount,2);
    await event('save-settings-btn');assert.equal(state.saveState,'saved');assert.ok(ctx.__L79.node('saved-toast'));
    if(field==='endpoint'){ctx.__cavettoAppDrive('endpoint','https://example.com/drive');await settle();assert.equal(state.endpoint,'https://example.com/drive');assert.equal(state.saveState,'idle');assert.equal(ctx.__L79.node('saved-toast'),null);}
   }
   checks.push({field,passed:true,environment:state.selectedEnv,retryCount:state.retryCount});
  }catch(error){checks.push({field,passed:false,error:String(error)});}
 }
 const report={green,mode:'actual compiled Solid App/renderer/Scene input and inspector observation; no Native GUI claim',checks,passed:checks.every(c=>c.passed)};console.log(JSON.stringify(report));process.exitCode=report.passed?0:1;
}finally{await fs.rm(tmp,{recursive:true,force:true});}
