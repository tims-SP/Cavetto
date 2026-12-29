// Run in a dedicated reference Node process. The application runtime only
// receives the shared adapter, never the reference implementation.
'use strict';

const assert = require('node:assert/strict');
const { reference_node_version: version } = require('./builtin-registry.json');
assert.equal(process.versions.node, version);
const { Buffer: reference, TextEncoder: NativeEncoder, TextDecoder: NativeDecoder } = globalThis;
const nativeFrom = reference.from;
const nativeDecode = reference.prototype.toString;
require('./encoding-smoke.cjs');

// Bundle the browser adapter just as the guest does. Direct Node resolution
// would use the reference process's own builtin Buffer.
const { outputFiles } = require('esbuild').buildSync({
  entryPoints: [require.resolve('./host-globals.cjs')], platform: 'browser',
  // Only argument diagnostics need util.inspect. Keep Buffer and codecs bundled.
  external: ['node:util'],
  bundle: true, write: false, format: 'cjs',
});
const fs = require('node:fs');
const path = require('node:path');
const directory = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'cavetto-encoding-'));
try {
  const entry = path.join(directory, 'adapter.cjs');
  fs.writeFileSync(entry, outputFiles[0].contents, { flag: 'wx' });
  require(entry).installEncoding();
} finally {
  fs.rmSync(directory, { recursive: true, force: true });
}
const { Buffer: guest, TextEncoder: GuestEncoder, TextDecoder: GuestDecoder } = globalThis;
assert.notEqual(guest, reference);
assert.notEqual(GuestEncoder, NativeEncoder);
assert.notEqual(GuestDecoder, NativeDecoder);

// An empty view does not flush an incomplete character in streaming mode.
// A detached or out-of-bounds DataView throws when its byteLength is read.
const source = Uint8Array.of(0x58, 0x82, 0xac, 0x59);
const fromOtherRealm = require('node:vm').runInNewContext('Uint8Array.of(65, 66).buffer');
const tail = new DataView(source.buffer, 1, 2);
const transferred = new ArrayBuffer(4);
const old = new DataView(transferred, 1, 2);
structuredClone(transferred, { transfer: [transferred] });
const shrinking = new ArrayBuffer(4, { maxByteLength: 8 });
const outside = new DataView(shrinking, 1, 2);
shrinking.resize(1);
for (const Decoder of [NativeDecoder, GuestDecoder]) {
  const decoder = new Decoder();
  assert.equal(decoder.decode(fromOtherRealm), 'AB');
  for (const empty of [old, outside, new DataView(source.buffer, 0, 0)]) {
    assert.equal(decoder.decode(empty), '');
    assert.equal(decoder.decode(Uint8Array.of(0xe2), { stream: true }), '');
    assert.equal(decoder.decode(empty, { stream: true }), '');
    assert.equal(decoder.decode(tail), '€');
    assert.equal(decoder.decode(Uint8Array.of(0xe2), { stream: true }), '');
    assert.equal(decoder.decode(empty), '\ufffd');
    const fatal = new Decoder('utf-8', { fatal: true });
    fatal.decode(Uint8Array.of(0xe2), { stream: true });
    assert.throws(() => fatal.decode(empty), { name: 'TypeError', code: 'ERR_ENCODING_INVALID_ENCODED_DATA' });
  }
}

assert.equal(reference.from, nativeFrom);
assert.equal(reference.prototype.toString, nativeDecode);
const encoder = new GuestEncoder();
const native = new NativeEncoder();
// The smoke module above runs on reference globals. Check both implementations
// explicitly, including a destination that spoofs Symbol.toStringTag.
for (const [text, dst] of [
  [null, new Uint8Array(1)], ['x', new Uint8ClampedArray(1)],
  ['x', {}], ['x', { [Symbol.toStringTag]: 'Uint8Array' }],
]) {
  for (const codec of [native, encoder]) {
    assert.throws(() => codec.encodeInto(text, dst), {name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE'});
  }
}

const seed = 5211;
let state = seed;
function next() {
  state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
  return state;
}

const checks = { decode: 0, encode: 0, encodeInto: 0 };

function compareBytes(data) {
  const actual = guest.from(data);
  const expected = reference.from(data);
  const start = (next() % (data.length + 3)) - 2;
  const end = (next() % (data.length + 3)) - 1;
  assert.equal(actual.toString(), expected.toString());
  assert.equal(actual.toString('utf8', start, end), expected.toString('utf8', start, end));
  checks.decode += 2;
}

function compareString(text) {
  const actual = guest.from(text);
  const expected = reference.from(text);
  assert.equal(guest.byteLength(text), expected.length);
  assert.ok(expected.equals(actual));
  assert.ok(expected.equals(encoder.encode(text)));
  assert.equal(actual.toString(), expected.toString());
  checks.encode++;
}

// Include every pair of bytes and longer malformed sequences.
for (let i = 0; i < 65536; i++) compareBytes([i >> 8, i & 255]);
for (let i = 0; i < 24000; i++) {
  compareBytes(Uint8Array.from({ length: next() % 101 }, () => next() >>> 24));
}
for (let i = 0; i < 5000; i++) {
  const points = Array.from({ length: next() % 36 },
    () => next() >>> 31 ? next() % 0x110000 : next() % 0x10000);
  const text = String.fromCodePoint(...points);
  compareString(text);
  const a = new Uint8Array(next() % 100 + 4).fill(0x33);
  const b = a.slice();
  assert.deepEqual(encoder.encodeInto(text, a.subarray(2, -2)), native.encodeInto(text, b.subarray(2, -2)));
  assert.deepEqual(a, b);
  checks.encodeInto++;
}
for (const suffix of ['🔥', '文', 'é', '\ud800', '\udc00', '\ud800\ud800a\udc00',
  '\ud800\ud801\udc02', '\udc00\ud801\udc02', '😀\0x\u0800', '']) {
  for (const length of [4094, 4095, 4096, 4097, 8191]) {
    compareString('a'.repeat(length) + suffix + suffix + 'z');
  }
}
console.log(JSON.stringify({ version: process.version, seed, checks }));
