// Shared JS host-facing web API adapters, used by both native and WASI.
const {Buffer}=require('buffer');
const from = Buffer.from;
const byteLength = Buffer.byteLength;
// Count or write complete Unicode scalar values. codePointAt joins a valid
// surrogate pair. Any surrogate still returned is malformed and becomes U+FFFD.
// Never allocate a per-byte JS array, including when only measuring the input.
function transcode(text, destination) {
  const capacity = destination ? destination.length : Infinity;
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

exports.installEncoding = () => {
  Buffer.from = function (value, encodingOrOffset, length) {
    if (typeof value === 'string' && utf8(encodingOrOffset)) return encode(value, true);
    return from.call(this, value, encodingOrOffset, length);
  };
  Buffer.byteLength = function (value, encoding) {
    if (typeof value === 'string' && utf8(encoding)) return utf8Length(value);
    return byteLength.apply(this, arguments);
  };
 globalThis.Buffer=Buffer;
 const {TextEncoder, TextDecoder}=require("./text-encoding.ts");
 Object.assign(globalThis,{TextEncoder, TextDecoder});
 require("./buffer-codecs.ts").installBufferCodecs();
 globalThis.DOMException??=require("./dom-exception.ts").DomError;
 globalThis.btoa=function btoa(input) {
   if(!arguments.length) throw new TypeError("btoa requires an argument");
   const text=`${input}`;
   if(/[^\x00-\xff]/.test(text))throw new DOMException("Invalid character","InvalidCharacterError");
   return Buffer.from(text,"latin1").toString("base64");
 };
 globalThis.atob=function atob(input) {
   if(!arguments.length) throw new TypeError("atob requires an argument");
   let text=`${input}`.replace(/[\t\n\f\r ]/g,"");
   if(text.length%4===0) text=text.replace(/={1,2}$/,"");
   if(text.length%4===1 || /[^A-Za-z0-9+/]/.test(text))throw new DOMException("Invalid character","InvalidCharacterError");
   return Buffer.from(text,"base64").toString("latin1");
 };
};
exports.installCrypto=crypto=>{globalThis.crypto=crypto.webcrypto;globalThis.CryptoKey=crypto.CryptoKey;};
