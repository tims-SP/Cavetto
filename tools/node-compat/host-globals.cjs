// Shared JS host-facing web API adapters, used by both native and WASI.
const {Buffer}=require('buffer');
exports.installEncoding=()=>{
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
