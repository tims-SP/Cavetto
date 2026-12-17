const fixture=require('./r7-key-fixtures.json'),{Buffer}=require('buffer');
const check=(v,m)=>{if(!v)throw Error(m)};
function fails(fn,label){let err;try{fn()}catch(e){err=e}check(err,label);check(typeof err.code==='string'&&err.code.length>0,label+' error code')}
module.exports=function workload(crypto){
 const entry=fixture.entries.find(e=>e.type==='rsa');
 const pub=crypto.createPublicKey(entry.publicPem),priv=crypto.createPrivateKey(entry.privatePem);
 const data=Buffer.from('cavetto R8.2 OAEP payload');
 const c1=crypto.publicEncrypt(pub,data);
 check(Buffer.isBuffer(c1)&&c1.length===256,'default OAEP ciphertext length');
 check(crypto.privateDecrypt(priv,c1).equals(data),'default sha1 OAEP roundtrip');
 for(const h of ['sha1','sha256','sha384','sha512']){
  const cipher=crypto.publicEncrypt({key:pub,padding:crypto.constants.RSA_PKCS1_OAEP_PADDING,oaepHash:h},data);
  check(cipher.length===256,h+' ciphertext length');
  check(crypto.privateDecrypt({key:priv,oaepHash:h},cipher).equals(data),h+' OAEP roundtrip');
 }
 const label=Buffer.from('context-a');
 const lc=crypto.publicEncrypt({key:pub,oaepHash:'sha256',oaepLabel:label},data);
 check(crypto.privateDecrypt({key:priv,oaepHash:'sha256',oaepLabel:label},lc).equals(data),'OAEP label roundtrip');
 fails(()=>crypto.privateDecrypt({key:priv,oaepHash:'sha256',oaepLabel:Buffer.from('context-b')},lc),'OAEP label mismatch rejected');
 const tampered=Buffer.from(lc);tampered[10]^=1;
 fails(()=>crypto.privateDecrypt({key:priv,oaepHash:'sha256',oaepLabel:label},tampered),'tampered ciphertext rejected');
 check(crypto.privateDecrypt({key:entry.privatePem,oaepHash:'sha256',oaepLabel:label},lc).equals(data),'raw private PEM input');
 check(crypto.publicEncrypt({key:entry.publicPem,oaepHash:'sha256',oaepLabel:label},data).length===256,'raw public PEM input');
 fails(()=>crypto.privateDecrypt(pub,lc),'public key decrypt rejected');
 fails(()=>crypto.publicEncrypt(pub,Buffer.alloc(300),{}),'oversized plaintext rejected');
 fails(()=>crypto.publicEncrypt({key:pub,padding:crypto.constants.RSA_PKCS1_PADDING},data),'pkcs1 padding rejected');
 fails(()=>crypto.publicEncrypt({key:pub,oaepHash:'md5'},data),'md5 OAEP hash rejected');
 return {results:['rsa-oaep-sha1','rsa-oaep-sha256','rsa-oaep-sha384','rsa-oaep-sha512','oaep-label','tamper-reject','pem-input','error-paths']};
};
