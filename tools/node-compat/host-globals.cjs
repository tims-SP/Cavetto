// Shared JS host adapters. Keep one Buffer constructor across both bootstraps,
// the builtin registry, streams and applications.
// The trailing slash resolves the pinned package even in a Node-based tool.
const { Buffer } = require('buffer/');
const from = Buffer.from;
const byteLength = Buffer.byteLength;
const toString = Buffer.prototype.toString;
const typedArray = Object.getPrototypeOf(Uint8Array.prototype);
const typedArrayName = Object.getOwnPropertyDescriptor(typedArray, Symbol.toStringTag).get;
const typedArrayLength = Object.getOwnPropertyDescriptor(typedArray, 'length').get;

// Count or write complete Unicode scalar values. codePointAt joins a valid
// surrogate pair. Any surrogate still returned is malformed and becomes U+FFFD.
// Never allocate a per-byte JS array, including when only measuring the input.
function transcode(text, destination) {
  const capacity = destination ? typedArrayLength.call(destination) : Infinity;
  let read = 0;
  let written = 0;
  while (read < text.length && written < capacity) {
    let cp = text.codePointAt(read);
    if (cp < 0x80) {
      if (destination) destination[written] = cp;
      read++;
      written++;
      continue;
    }
    if (cp >= 0xd800 && cp <= 0xdfff) cp = 0xfffd;
    const count = cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
    if (written + count > capacity) break;
    if (destination) {
      let cursor = written;
      if (count === 4) {
        destination[cursor++] = 0xf0 | cp >> 18;
        destination[cursor++] = 0x80 | (cp >> 12 & 63);
      } else if (count === 3) {
        destination[cursor++] = 0xe0 | cp >> 12;
      }
      destination[cursor++] = count === 2 ? 0xc0 | cp >> 6 : 0x80 | (cp >> 6 & 63);
      destination[cursor] = 0x80 | (cp & 63);
    }
    read += count === 4 ? 2 : 1;
    written += count;
  }
  return { read, written };
}

function utf8Length(text) {
  return /[^\x00-\x7f]/.test(text) ? transcode(text).written : text.length;
}

function utf8(encoding) {
  return encoding === undefined || (typeof encoding === 'string' && /^utf-?8$/i.test(encoding));
}

function encode(text, buffer) {
  const size = utf8Length(text);
  const bytes = buffer ? Buffer.alloc(size) : new Uint8Array(size);
  transcode(text, bytes);
  return bytes;
}

// Read UTF-8 ranges in bounded UTF-16 chunks. Never split a
// surrogate pair between chunks. A malformed continuation starts the next
// sequence, so truncated input consumes just its valid prefix.
function decode(bytes, start, end) {
  if (end <= start) return '';
  const chunk = new Uint16Array(Math.min(4096, end - start + 1));
  let used = 0;
  let text = '';
  for (let i = start; i < end;) {
    let cp = bytes[i++];
    if (cp >= 0x80) {
      if (cp < 0xc2 || cp > 0xf4) cp = 0xfffd;
      else {
        const count = cp < 0xe0 ? 1 : cp < 0xf0 ? 2 : 3;
        let lo = cp === 0xe0 ? 0xa0 : cp === 0xf0 ? 0x90 : 0x80;
        let hi = cp === 0xed ? 0x9f : cp === 0xf4 ? 0x8f : 0xbf;
        cp &= 0x3f >> count;
        for (let j = 0; j < count; j++) {
          const b = i < end ? bytes[i] : -1;
          if (b < lo || b > hi) {
            cp = 0xfffd;
            break;
          }
          i++;
          cp = cp << 6 | (b & 63);
          lo = 0x80;
          hi = 0xbf;
        }
      }
    }
    if (cp > 0xffff) {
      cp -= 0x10000;
      chunk[used++] = 0xd800 | cp >> 10;
      cp = 0xdc00 | (cp & 1023);
    }
    chunk[used++] = cp;
    if (used >= chunk.length - 1) {
      text += String.fromCharCode.apply(null, chunk.subarray(0, used));
      used = 0;
    }
  }
  if (used) text += String.fromCharCode.apply(null, chunk.subarray(0, used));
  return text;
}

class TextEncoder {
  get encoding() { return 'utf-8'; }
  get [Symbol.toStringTag]() { return 'TextEncoder'; }

  encode(text = '') {
    return encode(`${text}`, false);
  }

  encodeInto(text, destination) {
    if (typeof text !== 'string' || typedArrayName.call(destination) !== 'Uint8Array') {
      throw Object.assign(new TypeError('Expected a string and Uint8Array'), { code: 'ERR_INVALID_ARG_TYPE' });
    }
    return transcode(text, destination);
  }
}

exports.installEncoding = () => {
  Buffer.from = function (value, encodingOrOffset, length) {
    if (typeof value === 'string' && utf8(encodingOrOffset)) return encode(value, true);
    return from.call(this, value, encodingOrOffset, length);
  };
  Buffer.byteLength = function (value, encoding) {
    if (typeof value === 'string' && utf8(encoding)) return utf8Length(value);
    return byteLength.apply(this, arguments);
  };
  Buffer.prototype.toString = function (encoding = undefined, start = 0, end = undefined) {
    if (utf8(encoding) && Number.isSafeInteger(start) && (end === undefined || Number.isSafeInteger(end))
        && typedArrayName.call(this) === 'Uint8Array') {
      const size = typedArrayLength.call(this);
      return decode(this, Math.max(0, start), end === undefined ? size : Math.min(size, end));
    }
    return toString.apply(this, arguments);
  };
  if (Buffer.prototype.toLocaleString === toString) Buffer.prototype.toLocaleString = Buffer.prototype.toString;
  globalThis.Buffer = Buffer;
  globalThis.TextEncoder = TextEncoder;
  globalThis.TextDecoder = class {
    decode(b = new Uint8Array()) {
      return Buffer.from(b.buffer || b, b.byteOffset || 0, b.byteLength).toString('utf8');
    }
  };
  globalThis.btoa = s => Buffer.from(String(s), 'latin1').toString('base64');
  globalThis.atob = s => Buffer.from(String(s), 'base64').toString('latin1');
};
exports.installCrypto=crypto=>{globalThis.crypto=crypto.webcrypto;globalThis.CryptoKey=crypto.CryptoKey;};
