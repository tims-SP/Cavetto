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
  return {ctx,get,nodes,text,drain,update,dispatch,click,numericId,warnings};
}

test('headers and selectable rows allocate the same space to their columns', () => {
  const f = fixture();
  const heading = f.get('edges').children[0];
  const row = f.get('edges-row-next');
  assert.equal(row.name, 'button');
  assert.deepEqual(heading.attrs.padding, [6, row.attrs.padding, 6, row.attrs.padding]);
  assert.equal(heading.attrs.gap, row.attrs.gap);
  for (const band of [heading, row]) {
    assert.deepEqual(band.children.map(cell => cell.attrs.flex), [1]);
  }
  assert.deepEqual(f.warnings, []);
});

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

test("reordering escaped row keys preserves live targets and rejects mismatched clicks", () => {
  const f = fixture();
  const zero = { id: 0, name: "Zero", revision: 1 };
  const zeroNode = f.numericId("edges-row-0");
  const retired = [f.numericId("edges-row-next")];
  assert.ok(Number.isSafeInteger(zeroNode) && Number.isSafeInteger(retired[0]));
  for (const [id, suffix, revision] of [
    ["a/b", "a%2Fb", 2], ["a%2Fb", "a%252Fb", 3], ["a/b", "a%2Fb", 4],
  ]) {
    const row = { id, name: `Revision ${revision}`, revision };
    const publicId = `edges-row-${suffix}`;
    const first = revision % 2 === 0;
    f.update({ rows: first ? [row, zero] : [zero, row], selected: 0 });
    const order = f.nodes().map(node => node.attrs?.id).filter(key => key?.startsWith("edges-row-"));
    assert.deepEqual(order, first ? [publicId, "edges-row-0"] : ["edges-row-0", publicId]);
    assert.equal(f.numericId("edges-row-0"), zeroNode);
    assert.equal(f.text(f.get(publicId)), row.name);
    const current = f.numericId(publicId);
    assert.ok(Number.isSafeInteger(current));
    for (const targetNodeId of [...retired, zeroNode]) {
      assert.equal(f.dispatch({ targetNodeId, publicId, eventType: "click" }), false);
      assert.equal(f.drain(), null, `wrong target selected ${publicId}`);
    }
    assert.equal(f.dispatch({ targetNodeId: current, publicId, eventType: "click" }), true);
    assert.deepEqual(f.drain(), { action: "select", id, row });
    assert.equal(f.get("edges-row-0").attrs.selected, true);
    assert.equal(f.get(publicId).attrs.selected, false);
    retired.push(current);
  }
  assert.deepEqual(f.warnings, []);
});
