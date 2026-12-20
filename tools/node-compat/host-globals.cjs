// Shared JS host-facing web API adapters, used by both native and WASI.
const {Buffer}=require('buffer');
exports.installEncoding=()=>{
 globalThis.Buffer=Buffer;
 const {TextEncoder, TextDecoder}=require("@exodus/bytes/encoding-lite.js");
 if (!Buffer.isEncoding("base64url")) {
   const isUrl = enc => typeof enc === "string" && enc.toLowerCase() === "base64url";
   const {isEncoding, byteLength, from} = Buffer;
   const {write, toString} = Buffer.prototype;
   Buffer.isEncoding = enc => isUrl(enc) || isEncoding(enc);
   // Avoid buffer 6's per-byte JS number arrays on large UTF-8 transfers.
   // Buffer.toString preserves the BOM, unlike the default web decoder.
   const encoder = new TextEncoder();
   const decoder = new TextDecoder("utf-8", {ignoreBOM: true});
   const utf8 = enc => enc === undefined || enc === "utf8" || enc === "utf-8";
   Buffer.from = (value, enc, len) => {
     if (typeof value === "string" && value.length >= 16384 && utf8(enc)) {
       return from(encoder.encode(value));
     }
     return from(value, isUrl(enc) ? "base64" : enc, len);
   };
   Buffer.byteLength = (value, enc) => byteLength(value, isUrl(enc) ? "base64" : enc);
   Buffer.prototype.write = function(value, offset, length, enc) {
     return write.call(this, value, isUrl(offset) ? "base64" : offset,
       isUrl(length) ? "base64" : length, isUrl(enc) ? "base64" : enc);
   };
   Buffer.prototype.toString = function(enc, start, end) {
     if (this.length >= 16384 && utf8(enc) && (start === undefined || start === 0) &&
         (end === undefined || end === this.length)) return decoder.decode(this);
     if (!isUrl(enc)) return toString.call(this, enc, start, end);
     return toString.call(this, "base64", start, end).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
   };
 }
 Object.assign(globalThis,{TextEncoder, TextDecoder});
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
