// Compiled component contract tests; these do not claim real Rune keyboard input.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import { after, test } from 'node:test';
import { buildApplication } from '../app-build.mjs';

const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'cavetto-table-edges-'));
after(() => fs.rm(dir, {recursive:true, force:true}));
const file = path.join(dir, 'table-edges.js');
await buildApplication({entry:'tests/fixtures/uik/data-table-edges.tsx', output:file,
  artifactId:'uik-table-edges:test', framework:'solid', profile:'debug'});
const source = await fs.readFile(file, 'utf8');
function fixture() {
  const warnings = [];
  const mutations = [];
  const ctx = {console:{...console,warn:(...values) => warnings.push(values.join(' '))},
    setTimeout, clearTimeout, queueMicrotask,
    cavettoEmit:batch => mutations.push(...JSON.parse(batch))};
  vm.runInNewContext(source, ctx, {filename:file});
  function nodes() {
    const found = [];
    const scan = node => {found.push(node);for (const child of node.children ?? []) scan(child);};
    scan(JSON.parse(ctx.__uikEdgesScene()));
    return found;
  }
  const get = id => nodes().find(node => node.attrs?.id === id);
  const text = node => node?.type === 'text' ? node.text : (node?.children ?? []).map(text).join('');
  const drain = () => JSON.parse(ctx.__cavettoReceive({type:'drain'}));
  const update = value => {ctx.__cavettoReceive({type:'state',value});ctx.__cavettoTick();};
  const dispatch = event => {const invoked=ctx.__cavettoDispatchEvent(event);ctx.__cavettoTick();return invoked;};
  const click = id => {assert.ok(get(id));assert.equal(dispatch({publicId:id,eventType:'click'}),true);return drain();};
  const numericId = id => mutations.findLast(op => op[0] === 'attr' && op[2] === 'id' && op[3] === id)?.[1];
  return {ctx,get,text,drain,update,dispatch,click,numericId,warnings};
}

test('same-key cloned replacement updates text and callback row without taking controlled selection', () => {
  const f=fixture();
  const before=f.numericId('edges-row-next');
  assert.ok(Number.isSafeInteger(before));
  f.update({rows:[{id:'next',name:'Changed',revision:2},{id:0,name:'Zero',revision:1}],selected:0});
  assert.equal(f.numericId('edges-row-next'),before,'same logical key retains its node');
  assert.equal(f.text(f.get('edges-row-next')),'Changed');
  assert.deepEqual(f.click('edges-row-next'),{action:'select',id:'next',row:{id:'next',name:'Changed',revision:2}});
  assert.equal(f.get('edges-row-0').attrs.selected,true);
  assert.deepEqual(f.warnings,[]);
});

test('missing controlled selection does not select a string key named undefined', () => {
  const f=fixture();
  f.update({rows:[{id:'undefined',name:'No selection',revision:1},{id:0,name:'Zero',revision:1}]});
  assert.equal(f.get('edges-row-undefined').attrs.selected,false);
  assert.equal(f.get('edges-row-0').attrs.selected,false);
  f.update({rows:[{id:'undefined',name:'Explicit selection',revision:2}],selected:'undefined'});
  assert.equal(f.get('edges-row-undefined').attrs.selected,true);
  assert.deepEqual(f.warnings,[]);
});

test('retired numeric node cannot activate a new row with the same public identity', () => {
  const f=fixture();
  const retired=f.numericId('edges-row-next');
  assert.ok(Number.isSafeInteger(retired));
  f.update({rows:[{id:0,name:'Zero',revision:1}]});
  assert.equal(f.get('edges-row-next'),undefined);
  assert.equal(f.dispatch({targetNodeId:retired,publicId:'edges-row-next',eventType:'click'}),false);
  assert.equal(f.drain(),null);
  f.update({rows:[{id:'next',name:'Recreated',revision:3}]});
  const current=f.numericId('edges-row-next');
  assert.notEqual(current,retired);
  assert.equal(f.dispatch({targetNodeId:retired,publicId:'edges-row-next',eventType:'click'}),false);
  assert.equal(f.drain(),null);
  assert.deepEqual(f.click('edges-row-next'),{action:'select',id:'next',row:{id:'next',name:'Recreated',revision:3}});
  assert.deepEqual(f.warnings,[]);
});

test('custom cell accessor observes same-key replacement and retires without orphan effects', () => {
  const f=fixture();
  f.update({rows:[{id:'next',name:'Rendered',revision:1}],custom:true});
  assert.equal(f.text(f.get('custom-cell')),'Rendered / 1');
  f.update({rows:[{id:'next',name:'Replaced',revision:2}],custom:true});
  assert.equal(f.text(f.get('custom-cell')),'Replaced / 2');
  f.update({rows:[],custom:true});
  assert.equal(f.get('custom-cell'),undefined);
  f.update({rows:[{id:'next',name:'Recreated',revision:3}],custom:true});
  assert.equal(f.text(f.get('custom-cell')),'Recreated / 3');
  assert.deepEqual(f.warnings,[]);
});
