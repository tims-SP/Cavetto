const assert=require('assert'),crypto=require('crypto'),{Buffer}=require('buffer');
const jwt=require('jsonwebtoken');
const jose=require('jose');
const {webcrypto:{subtle}}=crypto;
const core=typeof cavettoEmit==='function';
if(core)cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
const status=v=>{if(core)cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));else{console.log(JSON.stringify(v));if(v.status!=='PASS')process.exitCode=1}};
async function main(){
 const data=Buffer.alloc(1024*1024,0x61),h=crypto.createHash('sha256');
 for(let i=0;i<4;i++)h.update(data);
 const large=h.digest('hex');assert.strictEqual(large,'299285fc41a44cdb038b9fdaf494c76ca9d0c866672b2b266c1a0c17dda60a05');
 const p=crypto.createHash('sha512').update('prefix'),copy=p.copy();assert.strictEqual(p.update('A').digest('hex').length,128);assert.strictEqual(copy.update('B').digest('hex').length,128);
 assert.strictEqual(crypto.createHmac('sha256','key').update('The quick brown fox jumps over the lazy dog').digest('hex'),'f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8');
 assert.strictEqual(crypto.pbkdf2Sync('password','salt',2,32,'sha256').toString('hex'),'ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43');
 const hk=crypto.hkdfSync('sha256',Buffer.alloc(22,0x0b),Buffer.from('000102030405060708090a0b0c','hex'),Buffer.from('f0f1f2f3f4f5f6f7f8f9','hex'),42);assert.strictEqual(Buffer.from(hk).toString('hex'),'3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865');
 const derived=await new Promise((resolve,reject)=>crypto.pbkdf2('password','salt',2,32,'sha256',(e,b)=>e?reject(e):resolve(b)));
 assert.strictEqual(derived.toString('hex'),'ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43');
 assert(crypto.timingSafeEqual(derived,derived));assert(!crypto.timingSafeEqual(derived,Buffer.alloc(32)));assert.throws(()=>crypto.timingSafeEqual(derived,Buffer.alloc(1)));
 const random=Buffer.alloc(128);crypto.randomFillSync(random,2,16);assert.strictEqual(random[1],0);assert.strictEqual(random[18],0);assert(random.subarray(2,18).some(x=>x!==0));assert.strictEqual(crypto.randomBytes(128).length,128);
 const key=Buffer.from('a real secret with at least thirty-two bytes');
 const token=jwt.sign({sub:'cavetto'},key,{algorithm:'HS256',noTimestamp:true});assert.strictEqual(jwt.verify(token,key,{algorithms:['HS256']}).sub,'cavetto');assert.throws(()=>jwt.verify(token,Buffer.from('bad'),{algorithms:['HS256']}));
 const jws=await new jose.SignJWT({sub:'cavetto'}).setProtectedHeader({alg:'HS384'}).sign(key);
 assert.strictEqual((await jose.jwtVerify(jws,key,{algorithms:['HS384']})).payload.sub,'cavetto');
 const aes=Buffer.alloc(32,7);const jwe=await new jose.CompactEncrypt(Buffer.from('private payload')).setProtectedHeader({alg:'dir',enc:'A256GCM'}).encrypt(aes);
 assert.strictEqual(Buffer.from((await jose.compactDecrypt(jwe,aes)).plaintext).toString(),'private payload');
 const parts=jwe.split('.');parts[4]=(parts[4][0]==='A'?'B':'A')+parts[4].slice(1);await assert.rejects(()=>jose.compactDecrypt(parts.join('.'),aes));
 const k=await subtle.importKey('raw',aes,{name:'HMAC',hash:'SHA-256'},false,['sign']);await assert.rejects(()=>subtle.exportKey('raw',k));await assert.rejects(()=>subtle.verify('HMAC',k,new Uint8Array(32),data));
 const generated=await subtle.generateKey({name:'HMAC',hash:'SHA-256',length:256},false,['sign','verify']);
 await assert.rejects(()=>subtle.exportKey('raw',generated));const signature=await subtle.sign('HMAC',generated,Buffer.from('generated'));assert(await subtle.verify('HMAC',generated,signature,Buffer.from('generated')));
 // 1000 native PBKDF2 jobs in one turn exercise bounded admission and
 // completion delivery (low iteration vector, not a password policy).
 const base=await subtle.importKey('raw',Buffer.from('password'),'PBKDF2',false,['deriveKey']);
 const dk=await subtle.deriveKey({name:'PBKDF2',salt:Buffer.from('salt'),iterations:2,hash:'SHA-256'},base,{name:'AES-GCM',length:256},false,['encrypt','decrypt']);await assert.rejects(()=>subtle.exportKey('raw',dk));const iv=new Uint8Array(12);const encrypted=await subtle.encrypt({name:'AES-GCM',iv},dk,Buffer.from('derived key'));assert.strictEqual(Buffer.from(await subtle.decrypt({name:'AES-GCM',iv},dk,encrypted)).toString(),'derived key');
 const group=await Promise.all(Array.from({length:1000},()=>new Promise((resolve,reject)=>crypto.pbkdf2('password','salt',2,32,'sha256',(e,b)=>e?reject(e):resolve(b)))));
 assert(group.every(x=>x.equals(derived)));
 // Native key allocations are mostly invisible to the JS heap. Exercise
 // pressure-triggered GC between host turns without an unbounded handle table.
 for(let round=0;round<3;round++){for(let i=0;i<1500;i++)await subtle.importKey('raw',aes,{name:'HMAC',hash:'SHA-256'},false,['sign']);await new Promise(r=>setTimeout(r,1))}

 return {status:'PASS',large,cryptoJobs:1000,packages:['jsonwebtoken HS256','jose HS384','jose A256GCM'],asyncPbkdf2:true,authenticatedEncryption:true,nonExtractable:true};
}
main().then(status,e=>status({status:'FAIL',error:String(e),stack:e.stack}));
