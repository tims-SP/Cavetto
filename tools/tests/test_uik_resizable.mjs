import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import {buildApplication} from '../app-build.mjs';
const dir=await fs.mkdtemp(path.join(os.tmpdir(),'cavetto-resizable-test-'));
try {
 const output=path.join(dir,'split.js');
 await buildApplication({entry:'tests/fixtures/uik/resizable.tsx',output,artifactId:'uik-resizable:test',framework:'solid',profile:'debug'});
 const warnings=[];const ctx={console:{...console,warn:(...v)=>warnings.push(v.join(' '))},setTimeout,clearTimeout,queueMicrotask,cavettoEmit:()=>{}};
 vm.runInNewContext(await fs.readFile(output,'utf8'),ctx,{filename:output});
 const get=id=>{const list=[JSON.parse(ctx.__uikScene())];while(list.length){const n=list.pop();if(n.attrs?.id===id)return n;list.push(...(n.children??[]));}};
 const update=value=>{ctx.__cavettoReceive({type:'state',value});ctx.__cavettoTick();};
 const event=(id,eventType='click',value)=>{ctx.__cavettoDispatchEvent({publicId:id,eventType,value});ctx.__cavettoTick();return JSON.parse(ctx.__cavettoReceive({type:'drain'}));};
 assert.equal(get('split-control')?.attrs.role,'slider','Resizable must expose the existing native captured drag control');
 assert.equal(get('split-left').attrs.flex,0.5);assert.equal(get('split-right').attrs.flex,0.5);
 assert.deepEqual(event('split-control-inc'),{action:'resize',value:55});
 assert.equal(get('split-left').attrs.flex,0.5,'controlled value waits for application update');
 update({percent:70});assert.equal(get('split-left').attrs.flex,0.7);assert.ok(Math.abs(get('split-right').attrs.flex-0.3)<1e-10);
 assert.deepEqual(event('split-control','change',65),{action:'resize',value:65});
 assert.equal(event('split-control','change',99),null,'out of range changes do not escape');
 update({percent:80});assert.equal(get('split-control-inc').attrs.disabled,true);assert.equal(event('split-control-inc'),null);
 update({percent:50,readOnly:true});assert.equal(get('split-control').attrs.disabled,true);assert.equal(event('split-control','change',60),null);
 update({percent:50,min:80,max:20});assert.equal(get('split-invalid').attrs.invalid,true);assert.equal(get('split-control'),undefined);
 update({percent:50});assert.equal(get('split-control').attrs.value,50);assert.deepEqual(warnings,[]);
 console.log('PASS compiled Resizable controlled width, bounds, disabled, invalid recovery and native control wiring');
} finally {await fs.rm(dir,{recursive:true,force:true});}
