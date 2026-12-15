const {Buffer}=require('buffer'),{Readable,Writable}=require('stream'),{pipeline}=require('stream/promises'),fixture=require('./r81-cipher-fixtures.json');
const check=(v,m)=>{if(!v)throw Error(m)};
async function rejects(fn,label){let failed=false;try{await fn()}catch{failed=true}check(failed,label)}
const hex=s=>Buffer.from(s,'hex'),base64url=b=>b.toString('base64').replaceAll('+','-').replaceAll('/','_').replace(/=+$/,'');
module.exports=async function run(c,jose,nodeJose,core=false){
 const start=Date.now(),subtle=c.webcrypto.subtle,outputs=[],algorithms=[];
 for(const f of fixture.entries){
  const raw=hex(f.key),key=c.createSecretKey(raw),iv=hex(f.iv),data=hex(f.data),aad=hex(f.aad),isAead=f.tag!==null;
  check(key.type==='secret'&&key.symmetricKeySize===raw.length&&key.equals(c.createSecretKey(raw)),'KeyObject properties');
  check(key.export().equals(raw),'KeyObject explicit export');
  const x=c.createCipheriv(f.name,key,iv),chunks=[];
  if(isAead)x.setAAD(aad);
  for(let i=0;i<data.length;){const n=[1,17,31,16,3][i%5];chunks.push(x.update(data.subarray(i,i+n)));i+=n}
  chunks.push(x.final());const encrypted=Buffer.concat(chunks),tag=isAead?x.getAuthTag():null;
  check(encrypted.toString('hex')===f.encrypted,f.name+' stock Node ciphertext');
  if(tag)check(tag.toString('hex')===f.tag,f.name+' stock Node tag');
  const dec=c.createDecipheriv(f.name,key,iv);if(tag){dec.setAAD(aad);dec.setAuthTag(tag)}
  const plain=[];for(let i=0;i<encrypted.length;i+=7)plain.push(dec.update(encrypted.subarray(i,i+7)));
  if(core&&tag)check(plain.every(b=>b.length===0),'Unauthenticated plaintext escaped');
  plain.push(dec.final());check(Buffer.concat(plain).equals(data),f.name+' fragmented decrypt');
  if(tag){
   const bad=Buffer.from(tag);bad[0]^=1;const d=c.createDecipheriv(f.name,key,iv);d.setAAD(aad);d.setAuthTag(bad);
   const before=d.update(encrypted);if(core)check(before.length===0,'unauthenticated plaintext emitted');
   await rejects(()=>d.final(),f.name+' invalid tag');
   await rejects(()=>d.update(encrypted),'failed cipher must be consumed');
  }
  if(f.name.endsWith('cbc')){
   const z=c.createCipheriv(f.name,key,iv).setAutoPadding(false),input=Buffer.alloc(32,3),enc=Buffer.concat([z.update(input.subarray(0,1)),z.update(input.subarray(1)),z.final()]);
   const d=c.createDecipheriv(f.name,key,iv).setAutoPadding(false);check(Buffer.concat([d.update(enc),d.final()]).equals(input),'no padding CBC');
   const zbad=c.createCipheriv(f.name,key,iv).setAutoPadding(false);zbad.update(Buffer.alloc(1));await rejects(()=>zbad.final(),'CBC incomplete block');
   const wrong=Buffer.from(encrypted);wrong[wrong.length-17]^=1;const bad=c.createDecipheriv(f.name,key,iv);bad.update(wrong);await rejects(()=>bad.final(),'CBC bad padding');
  }
  outputs.push({name:f.name,ciphertext:encrypted.toString('hex'),tag:tag?.toString('hex')??null});algorithms.push(f.name);
 }
 // Stock Node supports direct, chunked CBC and CTR streaming. Do not retain
 // whole output; hash each chunk through a normal Transform pipeline.
 const streamKey=c.createSecretKey(Buffer.alloc(32,9)),streamIv=Buffer.alloc(16,2),chunk=Buffer.alloc(65536,21),streamBytes=4*1024*1024,streamStart=Date.now();
 const streamResults={};
 for(const name of ['aes-256-cbc','aes-256-ctr']){
  let output=0;const hash=c.createHash('sha256'),enc=c.createCipheriv(name,streamKey,streamIv);
  await pipeline(Readable.from(Array.from({length:streamBytes/chunk.length},()=>chunk)),enc,new Writable({write(v,e,cb){hash.update(v);output+=v.length;cb()}}));
  check(output===streamBytes+(name.endsWith('cbc')?16:0),'stream output length');
  streamResults[name]={bytes:output,sha256:hash.digest('hex')};
 }
 const stream_ms=Date.now()-streamStart;
 // Direct JOSE JWE interoperates with independently implemented Node JWE.
 const raw=Buffer.alloc(32,43),key=c.createSecretKey(raw),message=Buffer.from('R8.1 authenticated npm workload');
 const token=await new jose.CompactEncrypt(message).setProtectedHeader({alg:'dir',enc:'A128CBC-HS256'}).encrypt(raw);
 check(Buffer.from((await jose.compactDecrypt(token,raw)).plaintext).equals(message),'JOSE CBC-HMAC');
 const gcm=await new jose.CompactEncrypt(message).setProtectedHeader({alg:'dir',enc:'A256GCM'}).encrypt(raw);
 check(Buffer.from((await jose.compactDecrypt(gcm,raw)).plaintext).equals(message),'JOSE GCM');
 let nodeJoseChecked=false,nodeJoseNativeCalls={encrypt:0,decrypt:0};
 if(nodeJose){
  const originalEncrypt=c.createCipheriv,originalDecrypt=c.createDecipheriv;
  c.createCipheriv=(...args)=>{const result=originalEncrypt(...args);nodeJoseNativeCalls.encrypt++;return result};
  c.createDecipheriv=(...args)=>{const result=originalDecrypt(...args);nodeJoseNativeCalls.decrypt++;return result};
  try{
  const k=await nodeJose.JWK.asKey({kty:'oct',k:base64url(raw)});
  for(const enc of ['A128CBC-HS256','A256GCM']){
   const j=await nodeJose.JWE.createEncrypt({format:'compact',fields:{alg:'dir',enc}},k).update(message).final();
   check(Buffer.from((await jose.compactDecrypt(j,raw)).plaintext).equals(message),'node-jose -> jose '+enc);
   const ref=await new jose.CompactEncrypt(message).setProtectedHeader({alg:'dir',enc}).encrypt(raw);
   check(Buffer.from((await nodeJose.JWE.createDecrypt(k).decrypt(ref)).plaintext).equals(message),'jose -> node-jose '+enc);
  }check(nodeJoseNativeCalls.encrypt>=2&&nodeJoseNativeCalls.decrypt>=2,"node-jose must use actual Node cipher API");nodeJoseChecked=true;
  }finally{c.createCipheriv=originalEncrypt;c.createDecipheriv=originalDecrypt;}
 }
 // 1000 simultaneously live CTR states, all finish; one underlying Rust key
 // may be released by GC after construction without affecting admitted state.
 const states=Array.from({length:1000},(_,i)=>{const iv=Buffer.alloc(16);iv.writeUInt32BE(i,12);return c.createCipheriv('aes-256-ctr',key,iv)});
 for(const x of states){check(x.update(message).length===message.length,'live cipher');check(x.final().length===0,'CTR final')}
 // 1000 WebCrypto encryptions and decryptions for each of CBC, CTR and GCM.
 const count=1000,block=Buffer.alloc(1024,19),durations={};
 for(const name of ['AES-CBC','AES-CTR','AES-GCM']){
  const k=key.toCryptoKey({name},false,['encrypt','decrypt']);
  await rejects(()=>subtle.exportKey('raw',k),'nonextractable alias');
  const ops=Array.from({length:count},(_,i)=>{const iv=Buffer.alloc(name==='AES-GCM'?12:16);iv.writeUInt32BE(i,iv.length-4);return name==='AES-CTR'?{name,counter:iv,length:128}:{name,iv}});
  const before=Date.now();const enc=await Promise.all(ops.map(op=>subtle.encrypt(op,k,block)));
  const dec=await Promise.all(ops.map((op,i)=>subtle.decrypt(op,k,enc[i])));
  check(dec.every(b=>Buffer.from(b).equals(block)),name+' concurrent batch');
  durations[name]=Date.now()-before;
  const wrong=await subtle.importKey('raw',raw,name,false,['encrypt']);await rejects(()=>subtle.decrypt(ops[0],wrong,enc[0]),'usage enforcement');
 }
 // Real npm workload, not merely API calls. Unique IV generation is left to
 // the package. The CBC-HMAC construction authenticates before decrypting.
 // A 16 KiB × 1000 GCM burst fits the existing 32 MiB task budget
 // only when the already-owned input is genuinely reused at completion.
 const big=Buffer.alloc(16*1024,55),bigKey=key.toCryptoKey({name:'AES-GCM'},false,['encrypt','decrypt']);
 const bigOps=Array.from({length:count},(_,i)=>{const iv=Buffer.alloc(12);iv[0]=1;iv.writeUInt32BE(i,8);return {name:'AES-GCM',iv}});
 const largeStart=Date.now(),bigEnc=await Promise.all(bigOps.map(op=>subtle.encrypt(op,bigKey,big)));
 const bigDec=await Promise.all(bigOps.map((op,i)=>subtle.decrypt(op,bigKey,bigEnc[i])));
 check(bigDec.every(v=>Buffer.from(v).equals(big)),'1000 x 16 KiB owned GCM queue');
 const large_batch_ms=Date.now()-largeStart;
 const jstart=Date.now(),tokens=await Promise.all(Array.from({length:count},()=>new jose.CompactEncrypt(message).setProtectedHeader({alg:'dir',enc:'A128CBC-HS256'}).encrypt(raw)));
 const opened=await Promise.all(tokens.map(t=>jose.compactDecrypt(t,raw)));check(opened.every(v=>Buffer.from(v.plaintext).equals(message)),'1000 JOSE messages');
 return {algorithms,outputs,streamBytes,streamResults,stream_ms,concurrent:count,batch_ms:durations,large_payload_bytes:big.length,large_batch_ms,jose_ms:Date.now()-jstart,nodeJose:nodeJoseChecked,nodeJoseNativeCalls,elapsed_ms:Date.now()-start};
}
