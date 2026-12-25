import fs from "node:fs/promises";
import path from "node:path";
import vm from "node:vm";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { solidPlugin } from "../app-build.mjs";
const repo=path.resolve(path.dirname(fileURLToPath(import.meta.url)),"../..").replaceAll("\\", "/");
const green=true;
const tmp=await fs.mkdtemp(path.join(process.env.TMPDIR || "/tmp","settings-redux-test-"));
try {
 const entry=tmp+"/entry.js";
 await fs.writeFile(entry,`import '${repo}/apps/settings-redux/main.tsx';import {getRoot,findById,getText} from '${repo}/shared/scene.js';globalThis.__L70={node:id=>{const node=findById(getRoot(),id);return node?{attrs:node.attrs,text:getText(node)}:null;}};`);
 const result=await build({entryPoints:[entry],write:false,bundle:true,platform:"neutral",format:"iife",conditions:["development","browser","module","default"],define:{"process.env.NODE_ENV":'"development"'},plugins:[solidPlugin(false,repo+"/renderers/solid.js")]});
 const code=result.outputFiles[0].text,checks=[];
 for(const field of ['telemetry','retries','endpoint','env']){
  const requests=[];const ctx={console,setTimeout,clearTimeout,queueMicrotask,Promise,performance,TextEncoder,Uint8Array,ArrayBuffer,process:{env:{NODE_ENV:'development'}},cavettoEmit:()=>{},__cavettoNetworkRequest:async request=>{requests.push({...JSON.parse(JSON.stringify(request.body)),url:request.url});return {data:{saved:true}};}};ctx.globalThis=ctx;ctx.self=ctx;vm.createContext(ctx);vm.runInContext(code,ctx);
  const settle=async()=>{await new Promise(r=>setTimeout(r,10));await ctx.__cavettoTick?.();};await settle();const state=()=>JSON.parse(ctx.__cavettoReadProviders('settings.redux.runtime')).values;const event=async(id,type='click',extra={})=>{assert.ok(ctx.__L70.node(id),id+' exists');ctx.__cavettoDispatchEvent({publicId:id,eventType:type,...extra});await settle();};
  try{
   if (field === 'telemetry') {
     const root = () => ctx.__L70.node('settings-redux-root').attrs;
     const dark = root().color;
     assert.ok(dark && dark !== root().background, 'provide a foreground for the Redux heading');
     for (const mode of ['light', 'dark']) {
       await event('theme-toggle-btn');
       assert.equal(root().theme, mode);
       assert.equal(root().color === dark, mode === 'dark');
       assert.notEqual(root().color, root().background);
       for (const id of ['reset-btn', 'race-mode-btn']) {
         assert.equal(ctx.__L70.node(id).attrs.color, root().color, id + ' follows the active foreground');
       }
     }
     assert.equal(requests.length, 0);
   }
   if(field==='telemetry'){await event('telemetry-switch');assert.equal(state().telemetryEnabled,false);assert.equal(ctx.__L70.node('telemetry-switch').attrs.checked,false);}
   await event('save-btn');assert.equal(state().saveState,'fault');assert.ok(ctx.__L70.node('retry-save-btn'));assert.equal(requests.length,0);
   await event('retry-save-btn');assert.equal(state().saveState,'saved');assert.ok(ctx.__L70.node('saved-toast'));if(field==='telemetry')assert.equal(requests[0].telemetryEnabled,false);
   if(field==='telemetry'){await event('telemetry-switch');assert.equal(state().telemetryEnabled,true);}
   if(field==='retries'){await event('retries-inc-btn');assert.equal(state().retries,2);}
   if(field==='endpoint'){await event('endpoint-input','input',{value:'https://example.com/new'});assert.equal(state().endpoint,'https://example.com/new');}
   if(field==='env'){await event('env-select-trigger');await event('env-select-option-production');assert.equal(state().env,'production');}
   assert.equal(state().saveState,'idle','editing '+field+' must invalidate saved status');assert.equal(ctx.__L70.node('saved-toast'),null);
   await event('save-btn');assert.equal(state().saveState,'saved');assert.ok(ctx.__L70.node('saved-toast'));assert.equal(state().saveAttemptCount,3);
   const payload=requests.at(-1);assert.equal(payload.telemetryEnabled,state().telemetryEnabled);assert.equal(payload.retries,state().retries);assert.equal(payload.env,state().env);assert.equal(payload.url,state().endpoint);checks.push({field,passed:true,attempts:state().saveAttemptCount,payload});
  }catch(error){checks.push({field,passed:false,error:String(error)});}
 }
 const report={green,mode:'actual compiled Redux App/Solid renderer/Scene dispatch + controlled network adapter; no Native GUI claim',checks,passed:checks.every(c=>c.passed)};console.log(JSON.stringify(report));process.exitCode=report.passed?0:1;
}finally{await fs.rm(tmp,{recursive:true,force:true});}
