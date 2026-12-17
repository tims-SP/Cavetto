const assert=require('assert'),crypto=require('crypto'),{Buffer}=require('buffer');
const {webcrypto:{subtle}}=crypto;
const core=typeof cavettoEmit==='function';
if(core)cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
const status=v=>{if(core)cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));else{console.log(JSON.stringify(v));if(v.status!=='PASS')process.exitCode=1}};
const hex=b=>Buffer.from(b).toString('hex');
let stage='init';
async function main(){
 stage='scrypt-sync';
 // RFC 7914 scrypt vectors.
 const vectors=[
  ['', '', 16, 1, 1, '77d6576238657b203b19ca42c18a0497f16b4844e3074ae8dfdffa3fede21442fcd0069ded0948f8326a753a0fc81f17e8d3e0fb2e0d3628cf35e20c38d18906'],
  ['password', 'NaCl', 1024, 8, 16, 'fdbabe1c9d3472007856e7190d01e9fe7c6ad7cbc8237830e77376634b3731622eaf30d92e22a3886ff109279d9830dac727afb94a83ee6d8360cbdfa2cc0640'],
  ['pleaseletmein', 'SodiumChloride', 16384, 8, 1, '7023bdcb3afd7348461c06cd81fd38ebfda8fbba904f8e3ea9b543f6545da1f2d5432955613f0fcf62d49705242a9af9e61e85dc0d651e40dfcf017b45575887'],
 ];
 for(const [pw,salt,N,r,p,exp] of vectors){
  const out=crypto.scryptSync(pw,salt,64,{N,r,p,maxmem:64*1024*1024});
  assert.strictEqual(hex(out),exp);
  const asyncOut=await new Promise((resolve,reject)=>crypto.scrypt(pw,salt,64,{N,r,p,maxmem:64*1024*1024},(e,v)=>e?reject(e):resolve(v)));
  assert.strictEqual(hex(asyncOut),exp);
 }
 assert.throws(()=>crypto.scryptSync('pw','salt',32,{N:1000}),e=>e.code==='ERR_CRYPTO_INVALID_SCRYPT_PARAMS');
 assert.throws(()=>crypto.scryptSync('pw','salt',32,{N:32768,r:8,maxmem:1024}),e=>e.code==='ERR_CRYPTO_INVALID_SCRYPT_PARAMS');
 assert.throws(()=>crypto.scryptSync('pw','salt',0),e=>e.code==='ERR_OUT_OF_RANGE');
 assert.throws(()=>crypto.scryptSync('pw','salt',32,{r:0}),e=>e.code==='ERR_OUT_OF_RANGE');
 stage='hkdf-import';
 // RFC 5869 case 1 through WebCrypto HKDF deriveBits and deriveKey.
 const ikm=Buffer.alloc(22,0x0b),salt=Buffer.from('000102030405060708090a0b0c','hex'),info=Buffer.from('f0f1f2f3f4f5f6f7f8f9','hex');
 const expected='3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865';
 const base=await subtle.importKey('raw',ikm,{name:'HKDF'},false,['deriveBits','deriveKey']);
 stage='hkdf-bits';
 assert.strictEqual(hex(await subtle.deriveBits({name:'HKDF',hash:'SHA-256',salt,info},base,42*8)),expected);
 stage='hkdf-key';
 const aes=await subtle.deriveKey({name:'HKDF',hash:'SHA-256',salt,info},base,{name:'AES-GCM',length:256},false,['encrypt','decrypt']);
 await assert.rejects(()=>subtle.exportKey('raw',aes));
 stage='hkdf-aes';const iv=new Uint8Array(12),ct=await subtle.encrypt({name:'AES-GCM',iv},aes,Buffer.from('hkdf deriveKey'));
 assert.strictEqual(Buffer.from(await subtle.decrypt({name:'AES-GCM',iv},aes,ct)).toString(),'hkdf deriveKey');
 await assert.rejects(()=>subtle.importKey('raw',ikm,{name:'HKDF'},true,['deriveBits']));
 await assert.rejects(()=>subtle.importKey('raw',ikm,{name:'HKDF'},false,['sign']));
 await assert.rejects(()=>subtle.deriveKey({name:'HKDF',hash:'MD5',salt,info},base,{name:'AES-GCM',length:256},false,['encrypt']));
 // Async Node hkdf with KeyObject remains interoperable.
 stage='node-hkdf';
 const hk=crypto.hkdfSync('sha256',ikm,salt,info,42);
 assert.strictEqual(hex(hk),expected);
 stage='hkdf-keyobj';
 const key=crypto.createSecretKey(ikm);
 assert.strictEqual(hex(crypto.hkdfSync('sha256',key,salt,info,42)),expected);
 const asyncHk=await new Promise((resolve,reject)=>crypto.hkdf('sha256',key,salt,info,42,(e,v)=>e?reject(e):resolve(v)));
 assert.strictEqual(hex(asyncHk),expected);
 return {status:'PASS',scryptVectors:vectors.length,hkdfWebCrypto:true,hkdfDeriveKey:true};
}
main().then(status,e=>status({status:'FAIL',stage,error:String(e),stack:e.stack}));
