import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { createHash } from 'node:crypto';
import { transformSync } from 'esbuild';

const source = readFileSync('platforms/web/cavetto-foundation.js', 'utf8');
const readImage = source.slice(source.indexOf('  async function readImage('), source.indexOf('  async function previewImage('));
const applyImages = source.slice(source.indexOf('  async function applyImages('), source.indexOf('  async function applyBooks('));
assert.ok(readImage.length && applyImages.length);
const sha = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');
const original = new Uint8Array([1, 2, 3, 4]);
const id = sha(original).slice(0, 16);
const mediaTS = readFileSync('apps/foundation/media-selection.ts', 'utf8');
const mediaJS = transformSync(mediaTS, {loader:'ts', format:'esm'}).code
  .replace(/^import .*?;\n/gms, '').replace(/export\s*\{[^}]*\};?/gms, '');
const ui = vm.runInNewContext(`(() => { ${mediaJS}; return {receiptText, publicMediaReceipt}; })()`);
for (const mode of ['missing', 'changed', 'target', 'readback', 'conflict'].filter(mode => !process.env.L72_CASE || mode === process.env.L72_CASE)) {
  let writes = 0;
  const library = {
    async readHome() {
      if (mode === 'missing') throw new Error('/private/source.png not found');
      return mode === 'changed' ? new Uint8Array([4, 3, 2, 1]) : original;
    },
    async writeHome() { writes++; if (mode === 'target') throw new Error('/private/destination denied');
      if (mode === 'conflict') throw new Error('conflict: private destination'); },
  };
  const scope = { library, IMAGE_LIMIT:1024, digest:async (b: Uint8Array) => sha(b),
    renderImage:async (b: Uint8Array) => ({arrayBuffer:async()=>b}),
    imageExportPath:()=>`Documents/images/image-${id}.png`,
    canCopyImage:false, indexes:{images:'images.json'}, unconfirmed:'Export unconfirmed.',
    mediaExportReceipt:async()=>mode === 'readback' ? {status:'unknown'} : {status:'saved'},
    persistMedia:async (_key: string, _old: unknown, value: unknown)=>value,
  };
  const apply = vm.runInNewContext(`(() => { ${readImage}; ${applyImages}; return applyImages; })()`, scope);
  const result = await apply({items:[{id, path:'/private/source.png', name:'source.png', edits:{}}]}, {action:'images_export', id});
  const expected = mode === 'missing' || mode === 'changed' ? 'source_unavailable' : 'The destination could not be written.';
  if (mode === 'readback') assert.equal(result.receipt.status, 'unknown');
  else {
    assert.equal(result.receipt.reason, expected, mode);
    const visible = ui.receiptText(result.receipt);
    assert.match(visible, mode === 'missing' || mode === 'changed' ? /Restore.*import.*again/ : mode === 'conflict' ? /Existing file/ : /folder access/);
  }
  assert.equal(writes, mode === 'missing' || mode === 'changed' ? 0 : 1, mode);
  const publicReceipt = ui.publicMediaReceipt({...result.receipt, error:'/private/secret', file:'/private/source.png'});
  assert.ok(!JSON.stringify(publicReceipt).includes('/private/'));
  if (mode === 'missing' || mode === 'changed') assert.equal(publicReceipt.reason, 'source_unavailable');
  console.log(mode, 'PASS');
}
