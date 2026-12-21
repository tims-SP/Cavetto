// The same checks run directly in reference Node, in the native filesystem
// suite, and in the WASI bootstrap. No host permission or file is required.
const { Buffer } = require('buffer');
function check(value, name) {
  if (!value) throw new Error('UTF-8 mismatch: ' + name);
}
function bytes(view, expected, name) {
  check(view.length === expected.length && expected.every((n, i) => view[i] === n), name);
}

check(Buffer === globalThis.Buffer, 'single Buffer constructor');
const encoder = new TextEncoder();
check(encoder.encoding === 'utf-8', 'encoding label');
const vectors = [
  ['', []],
  ['A\0\x7f', [65, 0, 127]],
  ['\u0080\u07ff\u0800', [194, 128, 223, 191, 224, 160, 128]],
  ['\ud7ff\ue000\uffff', [237, 159, 191, 238, 128, 128, 239, 191, 191]],
  ['\u{10000}\u{10ffff}', [240, 144, 128, 128, 244, 143, 191, 191]],
  ['\ud800z\udc00', [239, 191, 189, 122, 239, 191, 189], '\ufffdz\ufffd'],
  ['\ud800\ud800\udc00', [239, 191, 189, 240, 144, 128, 128], '\ufffd\u{10000}'],
  ['\ud800\ud800', [239, 191, 189, 239, 191, 189], '\ufffd\ufffd'],
];
for (const [text, expected, decoded = text] of vectors) {
  bytes(encoder.encode(text), expected, 'TextEncoder bytes');
  for (const encoding of [undefined, 'utf8', 'utf-8', 'UTF-8', 'Utf8']) {
    const buffer = Buffer.from(text, encoding);
    check(Buffer.isBuffer(buffer), 'returned Buffer');
    bytes(buffer, expected, 'Buffer bytes');
    check(Buffer.byteLength(text, encoding) === expected.length, 'byte length');
    check(buffer.toString(encoding) === decoded, 'round trip');
  }
}

// A short destination must not contain an incomplete sequence. Bytes
// beyond the supplied view remain untouched. read counts UTF-16 units.
const input = 'Aé界😀z';
const points = [[0, 0], [1, 1], [2, 3], [3, 6], [5, 10], [6, 11]];
const encoded = [65, 195, 169, 231, 149, 140, 240, 159, 152, 128, 122];
for (let length = 0; length <= 12; length++) {
  const dst = new Uint8Array(15).fill(42);
  const result = encoder.encodeInto(input, dst.subarray(1, length + 1));
  const [read, written] = points.filter(pair => pair[1] <= length).pop();
  check(result.read === read && result.written === written, 'partial byte counts');
  bytes(dst, [42, ...encoded.slice(0, written), ...new Array(14 - written).fill(42)], 'view bounds');
}
for (const [text, dst] of [[null, new Uint8Array(4)], ['abc', new Uint8ClampedArray(3)], ['x', {}]]) {
  let failed = false;
  try { encoder.encodeInto(text, dst); }
  catch (error) { failed = error instanceof TypeError && error.code === 'ERR_INVALID_ARG_TYPE'; }
  check(failed, 'invalid encodeInto argument');
}
for (const [data, expected] of [
  [[0xe1, 0x80, 0x41], '\ufffdA'], [[0xc0, 0x80], '\ufffd\ufffd'],
  [[0xed, 0xa0, 0x80], '\ufffd\ufffd\ufffd'], [[0xf4, 0x90, 0x80, 0x80], '\ufffd\ufffd\ufffd\ufffd'],
  [[0xf0, 0x90, 0x80], '\ufffd'], [[0xef, 0xbb, 0xbf, 65], '\ufeffA'],
]) check(Buffer.from(data).toString('utf8') === expected, 'malformed input or BOM');
for (const width of [4094, 4095, 4096]) {
  const text = 'a'.repeat(width) + '😀\0中文';
  check(Buffer.from(text).toString() === text, 'astral character at chunk boundary');
}
check(Buffer.from('A界Z').toString('utf8', 1, 3) === '\ufffd', 'truncated byte range');
check(Buffer.from('A界Z').toString('utf8', 2, 5) === '\ufffd\ufffdZ', 'offset into byte sequence');
const shared = new Uint8Array([34, 65, 66, 67, 35]);
const part = Buffer.from(shared.buffer, 1, 3);
shared[2] = 68;
check(part.toString('utf8', 1, 3) === 'DC', 'shared view and explicit offset');
check(Buffer.from('4oKs', 'base64').toString('hex') === 'e282ac', 'non-UTF-8 fallback');
