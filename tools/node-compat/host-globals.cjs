// Shared JS host-facing web API adapters, used by both native and WASI.
const {Buffer}=require('buffer');
exports.installEncoding=()=>{
 globalThis.Buffer=Buffer;
 globalThis.TextEncoder=class{encode(s=''){return Uint8Array.from(Buffer.from(String(s),'utf8'))}encodeInto(s,v){const bytes=this.encode(s),n=Math.min(bytes.length,v.length);v.set(bytes.subarray(0,n));return {read:n===bytes.length?String(s).length:0,written:n}}};
 globalThis.TextDecoder=class{decode(b=new Uint8Array()){return Buffer.from(b.buffer||b,b.byteOffset||0,b.byteLength).toString('utf8')}};

 globalThis.btoa=s=>Buffer.from(String(s),'latin1').toString('base64');
 globalThis.atob=s=>Buffer.from(String(s),'base64').toString('latin1');
};
exports.installCrypto=crypto=>{globalThis.crypto=crypto.webcrypto;globalThis.CryptoKey=crypto.CryptoKey;};
