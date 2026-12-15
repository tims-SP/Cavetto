// Reproducible public test vectors generated only by stock Node/OpenSSL.
const c=require('node:crypto');
const data=Buffer.from(Array.from({length:113},(_,i)=>(i*37+11)%256)),aad=Buffer.from('Cavetto R8.1 public test fixture');
const names=['aes-128-cbc','aes-192-cbc','aes-256-cbc','aes-128-ctr','aes-192-ctr','aes-256-ctr','aes-128-gcm','aes-256-gcm','chacha20-poly1305'];
const entries=names.map((name,j)=>{
 const length=name.startsWith('chacha')?32:Number(name.split('-')[1])/8,aead=name.endsWith('gcm')||name.startsWith('chacha');
 const key=Buffer.from(Array.from({length},(_,i)=>(i+j*13)%256)),iv=Buffer.from(Array.from({length:aead?12:16},(_,i)=>i+j*7)),x=c.createCipheriv(name,key,iv);
 if(aead)x.setAAD(aad);const encrypted=Buffer.concat([x.update(data),x.final()]);
 return {name,key:key.toString('hex'),iv:iv.toString('hex'),data:data.toString('hex'),aad:aad.toString('hex'),encrypted:encrypted.toString('hex'),tag:aead?x.getAuthTag().toString('hex'):null};
});
console.log(JSON.stringify({provenance:'Public deterministic fixture from stock Node '+process.version,entries},null,2));
