const fixture=require('./r7-key-fixtures.json'),{Buffer}=require('buffer');
const check=(v,m)=>{if(!v)throw Error(m)};
function fails(fn,label){let err;try{fn()}catch(e){err=e}check(err,label);check(typeof err.code==='string'&&err.code.length>0,label+' error code')}
module.exports=async function workload(crypto,jose,nodeJose){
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
 const pair=crypto.generateKeyPairSync('rsa',{modulusLength:2048});
 check(pair.publicKey.asymmetricKeyType==='rsa'&&pair.publicKey.asymmetricKeyDetails.modulusLength===2048,'Node RSA keygen metadata');
 const gc=crypto.publicEncrypt(pair.publicKey,data);
 check(crypto.privateDecrypt(pair.privateKey,gc).equals(data),'Node RSA keygen OAEP roundtrip');
 const encoded=crypto.generateKeyPairSync('rsa',{modulusLength:2048,publicKeyEncoding:{type:'spki',format:'pem'},privateKeyEncoding:{type:'pkcs8',format:'pem'}});
 check(typeof encoded.privateKey==='string'&&encoded.privateKey.startsWith('-----BEGIN PRIVATE KEY-----'),'RSA private PEM encoding');
 check(typeof encoded.publicKey==='string'&&encoded.publicKey.startsWith('-----BEGIN PUBLIC KEY-----'),'RSA public PEM encoding');
 fails(()=>crypto.generateKeyPairSync('rsa',{modulusLength:1024}),'RSA key size policy');
 const subtle=crypto.webcrypto.subtle,alg={name:'RSA-OAEP',hash:'SHA-256'};
 const wk=await subtle.importKey('jwk',entry.privateJwk,alg,true,['decrypt']);
 const wv=await subtle.importKey('jwk',entry.publicJwk,alg,true,['encrypt']);
 const wct=await subtle.encrypt(alg,wv,data);
 check(new Uint8Array(wct).length===256,'WebCrypto RSA-OAEP ciphertext length');
 check(Buffer.from(await subtle.decrypt(alg,wk,wct)).equals(data),'WebCrypto RSA-OAEP roundtrip');
 let bad=false;try{await subtle.decrypt(alg,wk,wct.slice(0,255))}catch{bad=true}check(bad,'WebCrypto RSA-OAEP rejects short ciphertext');
 const generated=await subtle.generateKey({name:'RSA-OAEP',modulusLength:2048,publicExponent:new Uint8Array([1,0,1]),hash:'SHA-256'},true,['encrypt','decrypt']);
 check(generated.publicKey.algorithm.modulusLength===2048&&generated.privateKey.algorithm.hash.name==='SHA-256','WebCrypto RSA-OAEP generated metadata');
 const gct=await subtle.encrypt({name:'RSA-OAEP'},generated.publicKey,data);
 check(Buffer.from(await subtle.decrypt({name:'RSA-OAEP'},generated.privateKey,gct)).equals(data),'WebCrypto RSA-OAEP generated roundtrip');
 for(const h of ['sha1','sha256','sha384','sha512']){
  for(const sl of [-2,-1,0,16]){
   const opts={padding:crypto.constants.RSA_PKCS1_PSS_PADDING,saltLength:sl};
   const sig=crypto.sign(h,data,{key:priv,...opts});
   check(crypto.verify(h,data,{key:pub,...opts},sig),`RSA-PSS ${h} saltLength=${sl}`);
  }
 }
 const pssSig=crypto.sign('sha256',data,{key:priv,padding:crypto.constants.RSA_PKCS1_PSS_PADDING,saltLength:16});
 check(!crypto.verify('sha256',data,{key:pub,padding:crypto.constants.RSA_PKCS1_PSS_PADDING,saltLength:32},pssSig),'RSA-PSS salt mismatch rejected');
 fails(()=>crypto.sign('sha256',data,{key:priv,padding:crypto.constants.RSA_PKCS1_PSS_PADDING,saltLength:999}),'RSA-PSS oversized salt rejected');
 if(jose){
  const pubKey=await jose.importSPKI(entry.publicPem,'RSA-OAEP-256');
  const privKey=await jose.importPKCS8(entry.privatePem,'RSA-OAEP-256');
  const jwe=await new jose.CompactEncrypt(new Uint8Array(data)).setProtectedHeader({alg:'RSA-OAEP-256',enc:'A256GCM'}).encrypt(pubKey);
  check(Buffer.from((await jose.compactDecrypt(jwe,privKey)).plaintext).equals(data),'jose RSA-OAEP-256 JWE');
  if(nodeJose){
   const nPub=await nodeJose.JWK.asKey(entry.publicPem,'pem');
   const nPriv=await nodeJose.JWK.asKey(entry.privatePem,'pem');
   const njwe=await nodeJose.JWE.createEncrypt({format:'compact',contentAlg:'A256GCM',fields:{alg:'RSA-OAEP-256'}},nPub).update(data).final();
   const dec=await nodeJose.JWE.createDecrypt(nPriv).decrypt(njwe);
   check(Buffer.from(dec.plaintext).equals(data),'node-jose RSA-OAEP-256 JWE');
   const cross=await jose.compactDecrypt(njwe,privKey);
   check(Buffer.from(cross.plaintext).equals(data),'node-jose -> jose RSA-OAEP-256');
   const crossDec=await nodeJose.JWE.createDecrypt(nPriv).decrypt(jwe);
   check(Buffer.from(crossDec.plaintext).equals(data),'jose -> node-jose RSA-OAEP-256');
  }
 }
 const asyncPair=()=>new Promise((resolve,reject)=>crypto.generateKeyPair('rsa',{modulusLength:2048},(e,pub,priv)=>e?reject(e):resolve([pub,priv])));
 const pairs=await Promise.all(Array.from({length:8},asyncPair));
 for(const [apub,apriv] of pairs){
  const c=crypto.publicEncrypt(apub,data);
  check(crypto.privateDecrypt(apriv,c).equals(data),'async RSA keygen roundtrip');
 }
 const encPem=priv.export({format:'pem',type:'pkcs8',cipher:'aes-256-cbc',passphrase:'secret'});
 check(encPem.includes('BEGIN ENCRYPTED PRIVATE KEY'),'encrypted PEM export');
 const encPriv=crypto.createPrivateKey({key:encPem,format:'pem',passphrase:'secret'});
 check(encPriv.type==='private'&&encPriv.asymmetricKeyType==='rsa','encrypted PEM import');
 fails(()=>crypto.createPrivateKey({key:encPem,format:'pem',passphrase:'wrong'}),'encrypted PEM wrong passphrase');
 const jwk=await subtle.exportKey('jwk',generated.publicKey);
 const reimported=await subtle.importKey('jwk',jwk,{name:'RSA-OAEP',hash:'SHA-256'},true,['encrypt']);
 check(Buffer.from(await subtle.decrypt({name:'RSA-OAEP'},generated.privateKey,await subtle.encrypt({name:'RSA-OAEP'},reimported,data))).equals(data),'WebCrypto RSA-OAEP JWK reimport');
 return {results:['rsa-oaep-sha1','rsa-oaep-sha256','rsa-oaep-sha384','rsa-oaep-sha512','oaep-label','tamper-reject','pem-input','error-paths','node-rsa-keygen','webcrypto-rsa-oaep','webcrypto-rsa-keygen','rsa-pss-saltlength','jose-jwe','node-jose-jwe','async-rsa-keygen-concurrency','encrypted-pem-roundtrip']};
};
