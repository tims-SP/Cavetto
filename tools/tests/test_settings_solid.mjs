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
 await fs.writeFile(entry,`import '${repo}/apps/settings-solid/main.tsx';import {auditPage} from '${repo}/apps/settings-solid/App.tsx';import {getRoot,findById,getText} from '${repo}/shared/scene.js';globalThis.__L79={auditPage,gridHeader:()=>findById(getRoot(),"audit-table").children.find(n=>n.name==="row").attrs,node:id=>{const node=findById(getRoot(),id);return node?{attrs:node.attrs,text:getText(node)}:null;}};`);
 const result=await build({entryPoints:[entry],write:false,bundle:true,platform:"neutral",format:"iife",conditions:["development","browser","module","default"],define:{"process.env.NODE_ENV":'"development"'},plugins:[solidPlugin(false,repo+"/renderers/solid.js")]});
 const code=result.outputFiles[0].text,checks=[];
 for(const field of ['endpoint','environment','telemetry','autoRetry','reset','auditPagination','attachment']){
  let state={};const ctx={console,setTimeout,clearTimeout,queueMicrotask,Promise,performance,TextEncoder,Uint8Array,ArrayBuffer,process:{env:{NODE_ENV:'development'}},cavettoEmit:()=>{},__cavettoInspectorPublish:(_module,value)=>{state=value;}};ctx.globalThis=ctx;ctx.self=ctx;vm.createContext(ctx);vm.runInContext(code,ctx);
  const settle=async()=>{await new Promise(r=>setTimeout(r,10));await ctx.__cavettoTick?.();};await settle();const event=async(id,type='click',extra={})=>{assert.ok(ctx.__L79.node(id),id+' exists');ctx.__cavettoDispatchEvent({publicId:id,eventType:type,...extra});await settle();};
  try{
   if (field === 'attachment') {
     const node = ctx.__L79.node;
     const pick = 'attach-file-btn-pick';
     const status = () => node('attachment-status')?.text;
     const file = () => node('attach-file-btn-name')?.text;
     const drop = name => ctx.__cavettoReceive({ type: 'file.drop', name, bytes: [123, 125] });
     let calls = 0;
     let response = 'denied';
     ctx.__cavettoCapabilityCall = (capability, action) => {
       calls++;
       assert.equal(capability, 'file.picker');
       assert.equal(action, 'pick');
       return { status: response };
     };
     await event('main-tabs-capabilities');
     assert.equal(drop('inactive.json'), 'false');
     await event('pick-file-cap-btn');
     assert.equal(calls, 1);
     assert.match(node('cap-status-label').text, /denied/);
     await event('main-tabs-settings');
     assert.doesNotMatch(node('attach-file-btn').text, /config-backup\.json/);
     assert.equal(file(), undefined);
     assert.match(status(), /denied/);
     assert.equal(drop('配置.json'), 'true');
     await settle();
     assert.equal(status(), undefined);
     assert.equal(file(), '配置.json');

     const palette = () => {
       const attrs = node(pick).attrs;
       const template = node('theme-toggle-btn').attrs;
       for (const key of ['color', 'borderColor', 'borderWidth', 'stateRecipes']) {
         assert.ok(attrs[key], key);
         assert.deepEqual(attrs[key], template[key], key);
       }
       return attrs.color;
     };
     const dark = palette();
     await event('theme-toggle-btn');
     assert.notEqual(palette(), dark);
     for (const [value, message] of [
       ['denied', /denied/], ['unsupported', /unavailable/], ['busy', /busy/],
       ['pending', /Waiting/], ['cancelled', /cancelled/], ['selected', /No file/],
     ]) {
       response = value;
       const before = calls;
       await event(pick);
       assert.equal(calls, before + 1);
       assert.match(status(), message);
       assert.equal(file(), '配置.json');
       assert.equal(drop(''), 'false');
       assert.match(status(), message);
     }
     ctx.__cavettoCapabilityCall = () => { throw Error('unexpected host error'); };
     await event(pick);
     assert.equal(status(), 'Could not open the file picker.');
     delete ctx.__cavettoCapabilityCall;
     await event(pick);
     assert.match(status(), /unavailable/);
     await event('main-tabs-capabilities');
     await event('pick-file-cap-btn');
     await event('main-tabs-settings');
     await event('theme-toggle-btn');
     assert.equal(palette(), dark);
     assert.equal(file(), '配置.json');
     assert.equal(drop('next.json'), 'true');
     await settle();
     assert.equal(file(), 'next.json');
     assert.equal(status(), undefined);
     assert.equal(state.saveState, 'idle');
     checks.push({field, passed: true, calls});
     continue;
   }
   if (field === 'endpoint') {
     const calendar = () => ctx.__L79.node('schedule-calendar').attrs;
     const month = ctx.__L79.node('schedule-calendar-month').text;
     const dark = calendar().background;
     await event('theme-toggle-btn');
     assert.notEqual(calendar().background, dark, 'calendar follows the light palette');
     assert.equal(calendar().background, ctx.__L79.node('schedule-card').attrs.background);
     await event('schedule-calendar-next');
     assert.notEqual(ctx.__L79.node('schedule-calendar-month').text, month);
     await event('theme-toggle-btn');
     assert.equal(calendar().background, dark);
     await event('schedule-calendar-prev');
     assert.equal(ctx.__L79.node('schedule-calendar-month').text, month);
   }
   if (field === 'auditPagination') {
    // The built-in 60-record sample has no partial or empty page.
    const project = (rows, page) => JSON.parse(JSON.stringify(ctx.__L79.auditPage(rows, page)));
    assert.deepEqual(project([], 6), {page: 1, totalPages: 0, rows: []});
    const sample = Array.from({ length: 21 }, (_, index) => index + 1);
    assert.deepEqual(project(sample, 6), {page: 3, totalPages: 3, rows: [21]});

    const pageStatus = () => ctx.__L79.node('audit-pagination-status').text;
    const row = number => ctx.__L79.node('audit-table-row-row-' + number);
    const mountedRows = () => Array.from({ length: 60 }, (_, index) => index + 1)
      .filter(number => row(number));
    const expectRows = first => {
      assert.equal(ctx.__L79.node('audit-table-vlist').attrs.itemCount, 10);
      assert.deepEqual(mountedRows(), Array.from({ length: 10 }, (_, index) => first + index));
      assert.ok(row(first).text.startsWith(String(first)));
    };

    await event('main-tabs-data');
    assert.equal(pageStatus(), 'Page 1 / 6');
    assert.equal(ctx.__L79.node('audit-pagination-prev').attrs.disabled, true);
    await event('audit-pagination-next');
    assert.equal(pageStatus(), 'Page 2 / 6');
    assert.equal(row(1), null, 'Next must retire page one rows');
    expectRows(11);

    const paletteAt = () => ({
      tabs: ctx.__L79.node('main-tabs-settings').attrs.background,
      grid: ctx.__L79.gridHeader().background,
      nav: ctx.__L79.node('audit-pagination-next').attrs.background,
      status: ctx.__L79.node('audit-pagination-status').attrs.color,
    });
    const darkPage = paletteAt();
    await event('theme-toggle-btn');
    assert.equal(pageStatus(), 'Page 2 / 6');
    expectRows(11);
    const lightPage = paletteAt();
    for (const key of Object.keys(darkPage)) {
      assert.notEqual(lightPage[key], darkPage[key], key + ' changes with the page theme');
    }
    await event('theme-toggle-btn');
    assert.deepEqual(paletteAt(), darkPage);
    expectRows(11);

    await event('main-tabs-settings');
    await event('main-tabs-data');
    assert.equal(pageStatus(), 'Page 2 / 6');
    expectRows(11);

    await event('audit-table-sort-seq');
    assert.equal(pageStatus(), 'Page 2 / 6');
    expectRows(41);
    await event('audit-table-sort-seq');
    expectRows(11);

    for (let current = 3; current <= 6; current++) {
      await event('audit-pagination-next');
      assert.equal(pageStatus(), 'Page ' + current + ' / 6');
      expectRows((current - 1) * 10 + 1);
    }
    assert.equal(ctx.__L79.node('audit-pagination-next').attrs.disabled, true);
    await event('audit-pagination-next');
    assert.equal(pageStatus(), 'Page 6 / 6');
    expectRows(51);

    await event('audit-pagination-prev');
    assert.equal(pageStatus(), 'Page 5 / 6');
    expectRows(41);
    checks.push({field,passed:true,pages:6,rowsPerPage:10});
    continue;
   }
   await event('env-select-trigger');await event('env-select-option-production');assert.equal(state.selectedEnv,'production');assert.match(ctx.__L79.node('env-select-trigger').text,/Production/);
   await event('save-settings-btn');assert.equal(state.saveState,'fault');assert.equal(state.retryCount,1);await event('retry-save-btn');assert.equal(state.saveState,'saved');assert.equal(state.retryCount,2);assert.ok(ctx.__L79.node('saved-toast'));
   if(field==='reset'){
    await event('open-dialog-btn');
    const darkPanel = ctx.__L79.node('confirm-dialog').attrs.background;
    await event('dialog-cancel-btn');
    await event('theme-toggle-btn');
    await event('open-dialog-btn');
    assert.notEqual(ctx.__L79.node('confirm-dialog').attrs.background, darkPanel, 'dialog follows the page theme');
    await event('dialog-cancel-btn');
    assert.equal(state.selectedEnv, 'production');
    assert.equal(state.saveState, 'saved');
    assert.equal(state.retryCount, 2);
    await event('theme-toggle-btn');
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
