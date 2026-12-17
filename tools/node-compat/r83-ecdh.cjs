const assert=require('assert'),crypto=require('crypto'),{Buffer}=require('buffer');
const {webcrypto:{subtle}}=crypto;
const core=typeof cavettoEmit==='function';
if(core)cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
const status=v=>{if(core)cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));else{console.log(JSON.stringify(v));if(v.status!=='PASS')process.exitCode=1}};
const hex=b=>Buffer.from(b).toString('hex');
let stage='init';
async function main(){
 stage='ecdh-node';
 // Fixed P-256 vector from Node/OpenSSL for an independent reference.
 {
  const a=crypto.createECDH('prime256v1');
  a.setPrivateKey(Buffer.from('0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20','hex'));
  assert.strictEqual(a.getPublicKey('hex').length,130);
  assert.strictEqual(a.getPublicKey('hex','compressed').length,66);
  const b=crypto.createECDH('prime256v1');
  b.setPrivateKey(Buffer.from('0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20','hex'));
  const peerRaw=Buffer.from('04143a2728636b2f346ec09aa499a9f0d6ddf78a5a07d4a0b574c77b5c40e340e53f04afeeedd2cfba032d9ea663ee8f347349ffe5e0ebb2dc47aada1c30affb37','hex');
  assert.strictEqual(b.computeSecret(peerRaw,'hex').length,32);
  assert.strictEqual(hex(b.computeSecret(peerRaw)),'dbec3121790762d2a0631677892d45b9bf8e63775ee6138621309c92f34ff69a');
  const peer=crypto.createECDH('prime256v1');
  assert.strictEqual(peer.setPublicKey(peerRaw),peer);
  assert.strictEqual(peer.getPublicKey('hex'),peerRaw.toString('hex'));
  assert.strictEqual(peer.setPublicKey(a.getPublicKey()),peer);
  assert.strictEqual(peer.setPrivateKey(Buffer.from('0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20','hex')),peer);
  assert.strictEqual(peer.computeSecret(peer.getPublicKey(),'hex').length,32);
  const fresh=crypto.createECDH('prime256v1');
  try{fresh.getPublicKey();assert.fail('no keys')}catch(e){assert.strictEqual(e.code,'ERR_CRYPTO_OPERATION_FAILED')}
  try{crypto.createECDH('x25519');assert.fail('x25519 ecdh')}catch(e){assert.strictEqual(e.code,'ERR_CRYPTO_INVALID_CURVE')}
 }
 {
  const a=crypto.createECDH('secp384r1');
  a.setPrivateKey(Buffer.from(Array.from({length:48},(_,i)=>i+1)));
  assert.strictEqual(a.getPublicKey('hex').length,194);
  assert.strictEqual(a.getPublicKey('hex','compressed').length,98);
  const peer=Buffer.from('0454d6677ea0a6a9ee5e9268e05aa881f44998071e003e7ec4d5c74228e0acf4e45b6024b28374838b32c4fb6e8440aeb152a707ebce2c1e4a801e1716df687c0002c2a08094f8c57146d7681eee4e7b29a5dccb240b097befb942644709044034','hex');
  assert.strictEqual(hex(a.computeSecret(peer)),'3c1dfbd77c608f63ef3bd22f45b78ca236436612c68f3d2727a48b92b3248733693fd96364d217028102345ce69866c4');
 }
 stage='ecdh-keys';
 const pairA=crypto.generateKeyPairSync('ec',{namedCurve:'prime256v1'});
 assert.strictEqual(pairA.privateKey.asymmetricKeyType,'ec');
 assert.deepStrictEqual(crypto.diffieHellman({privateKey:pairA.privateKey,publicKey:pairA.publicKey}),crypto.diffieHellman({privateKey:pairA.privateKey,publicKey:pairA.publicKey}));
 const pairB=crypto.generateKeyPairSync('ec',{namedCurve:'prime256v1'});
 const ab=crypto.diffieHellman({privateKey:pairA.privateKey,publicKey:pairB.publicKey});
 const ba=crypto.diffieHellman({privateKey:pairB.privateKey,publicKey:pairA.publicKey});
 assert.deepStrictEqual(ab,ba);
 const asyncDh=await new Promise((resolve,reject)=>crypto.diffieHellman({privateKey:pairA.privateKey,publicKey:pairB.publicKey},(e,v)=>e?reject(e):resolve(v)));
 assert.deepStrictEqual(asyncDh,ab);
 const xA=crypto.generateKeyPairSync('x25519'),xB=crypto.generateKeyPairSync('x25519');
 assert.strictEqual(xA.privateKey.asymmetricKeyType,'x25519');
 assert.deepStrictEqual(crypto.diffieHellman({privateKey:xA.privateKey,publicKey:xB.publicKey}),crypto.diffieHellman({privateKey:xB.privateKey,publicKey:xA.publicKey}));
 assert.strictEqual(crypto.diffieHellman({privateKey:xA.privateKey,publicKey:xB.publicKey}).length,32);
 stage='subtle-ecdh';
 const k=await subtle.generateKey({name:'ECDH',namedCurve:'P-256'},true,['deriveBits','deriveKey']);
 const pk=await subtle.generateKey({name:'ECDH',namedCurve:'P-256'},false,['deriveBits']);
 assert.deepStrictEqual(k.privateKey.algorithm,{name:'ECDH',namedCurve:'P-256'});
 assert.deepStrictEqual(k.publicKey.algorithm,{name:'ECDH',namedCurve:'P-256'});
 assert.deepStrictEqual(k.publicKey.usages,[]);
 const rawPub=await subtle.exportKey('raw',k.publicKey);
 assert.strictEqual(new Uint8Array(rawPub).length,65);
 const imported=await subtle.importKey('raw',rawPub,{name:'ECDH',namedCurve:'P-256'},true,[]);
 const bits256=await subtle.deriveBits({name:'ECDH',public:imported},k.privateKey,256);
 const bits128=await subtle.deriveBits({name:'ECDH',public:k.publicKey},k.privateKey,128);
 assert.strictEqual(new Uint8Array(bits256).length,32);
 assert.deepStrictEqual(new Uint8Array(bits128),new Uint8Array(bits256).slice(0,16));
 const bits7=await subtle.deriveBits({name:'ECDH',public:k.publicKey},k.privateKey,7);
 assert.strictEqual(new Uint8Array(bits7).length,1);
 assert.strictEqual(new Uint8Array(bits7)[0],new Uint8Array(bits256)[0]&0xfe);
 await assert.rejects(()=>subtle.deriveBits({name:'ECDH',public:pk.publicKey},k.privateKey,257),e=>e.name==='OperationError');
 await assert.rejects(()=>subtle.deriveBits({name:'ECDH',public:k.publicKey},pk.publicKey,256),e=>e.name==='InvalidAccessError');
 const sym=await subtle.deriveKey({name:'ECDH',public:k.publicKey},k.privateKey,{name:'AES-GCM',length:256},false,['encrypt','decrypt']);
 assert.deepStrictEqual(sym.algorithm,{name:'AES-GCM',length:256});
 assert.deepStrictEqual(sym.usages,['encrypt','decrypt']);
 await assert.rejects(()=>subtle.exportKey('raw',sym));
 const iv=new Uint8Array(12),ct=await subtle.encrypt({name:'AES-GCM',iv},sym,Buffer.from('ecdh deriveKey'));
 assert.strictEqual(Buffer.from(await subtle.decrypt({name:'AES-GCM',iv},sym,ct)).toString(),'ecdh deriveKey');
 const jwk=await subtle.exportKey('jwk',k.privateKey);
 assert.strictEqual(jwk.kty,'EC');assert.strictEqual(jwk.crv,'P-256');
 const k2=await subtle.importKey('jwk',jwk,{name:'ECDH',namedCurve:'P-256'},true,['deriveBits']);
 assert.deepStrictEqual(new Uint8Array(await subtle.deriveBits({name:'ECDH',public:k.publicKey},k2,256)),new Uint8Array(bits256));
 const pkcs8=await subtle.exportKey('pkcs8',k.privateKey);
 const k3=await subtle.importKey('pkcs8',pkcs8,{name:'ECDH',namedCurve:'P-256'},true,['deriveBits']);
 assert.deepStrictEqual(new Uint8Array(await subtle.deriveBits({name:'ECDH',public:k.publicKey},k3,256)),new Uint8Array(bits256));
 const spki=await subtle.exportKey('spki',k.publicKey);
 const k4=await subtle.importKey('spki',spki,{name:'ECDH',namedCurve:'P-256'},true,[]);
 assert.deepStrictEqual(new Uint8Array(await subtle.deriveBits({name:'ECDH',public:k4},k.privateKey,256)),new Uint8Array(bits256));
 stage='subtle-x25519';
 const x=await subtle.generateKey({name:'X25519'},true,['deriveBits','deriveKey']);
 const xp=await subtle.generateKey({name:'X25519'},true,['deriveBits']);
 assert.deepStrictEqual(x.privateKey.algorithm,{name:'X25519'});assert.deepStrictEqual(x.publicKey.usages,[]);
 const xraw=await subtle.exportKey('raw',x.publicKey);assert.strictEqual(new Uint8Array(xraw).length,32);
 const ximp=await subtle.importKey('raw',xraw,{name:'X25519'},true,[]);
 const xs=await subtle.deriveBits({name:'X25519',public:ximp},x.privateKey,256);
 assert.strictEqual(new Uint8Array(xs).length,32);
 assert.deepStrictEqual(new Uint8Array(await subtle.deriveBits({name:'X25519',public:xp.publicKey},xp.privateKey,128)).length,16);
 const x7=await subtle.deriveBits({name:'X25519',public:xp.publicKey},x.privateKey,7);
 assert.strictEqual(new Uint8Array(x7)[0],new Uint8Array(await subtle.deriveBits({name:'X25519',public:xp.publicKey},x.privateKey,8))[0]&0xfe);
 const xdk=await subtle.deriveKey({name:'X25519',public:xp.publicKey},x.privateKey,{name:'AES-GCM',length:128},false,['encrypt']);
 assert.deepStrictEqual(xdk.algorithm,{name:'AES-GCM',length:128});
 // Fixed X25519 JWK vector from Node v24.24.0.
 const fixedPriv=await subtle.importKey('jwk',{"key_ops":["deriveKey","deriveBits"],"ext":true,"kty":"OKP","crv":"X25519","x":"Pe1gnMCXrXjYUqOjft7ZVQTJkZQ9I96LhIRR2KFflWE","d":"yOXzFekKbTVw4Uk5yRJ17k5h6PwMovOkLkO2DozIg1Q"},{name:'X25519'},true,['deriveBits']);
 const fixedPub=await subtle.importKey('jwk',{"key_ops":[],"ext":true,"kty":"OKP","crv":"X25519","x":"ktE54Ri2Ly0ZZ66NayORMmoWc0u8qOBJDCz6fEoWCls"},{name:'X25519'},true,[]);
 assert.strictEqual(hex(await subtle.deriveBits({name:'X25519',public:fixedPub},fixedPriv,256)),'94cfa1048f21fab660cc564a22edee614fb79dbf83fa87d4ed59b706c33f1f56');
 const xjwk=await subtle.exportKey('jwk',x.privateKey);assert.strictEqual(xjwk.crv,'X25519');
 const xj=await subtle.importKey('jwk',xjwk,{name:'X25519'},true,['deriveBits']);
 assert.deepStrictEqual(new Uint8Array(await subtle.deriveBits({name:'X25519',public:xp.publicKey},xj,256)).length,32);
 await assert.rejects(()=>subtle.deriveBits({name:'X25519',public:xp.publicKey},x.privateKey,257),e=>e.name==='OperationError');
 await assert.rejects(()=>subtle.deriveBits({name:'X25519',public:k.publicKey},x.privateKey,256),e=>e.name==='InvalidAccessError');
 try{crypto.createECDH('x25519');assert.fail('x25519 ecdh')}catch(e){assert.strictEqual(e.code,'ERR_CRYPTO_INVALID_CURVE')}
 return {status:'PASS',ecdh:true,x25519:true};
}
main().then(status,e=>status({status:'FAIL',stage,error:String(e),stack:e.stack}));
