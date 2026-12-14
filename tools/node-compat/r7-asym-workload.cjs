const fixture=require('./r7-key-fixtures.json'),{Buffer}=require('buffer');
const check=(v,m)=>{if(!v)throw Error(m)};
async function rejects(fn,label){let failed=false;try{await fn()}catch{failed=true}check(failed,label)}
module.exports=async function workload(crypto,jose,jwt){
 const start=Date.now(),subtle=crypto.webcrypto.subtle,data=Buffer.from(fixture.message),results=[],signatures={};
 for(const f of fixture.entries){
  const {alg,hash,type}=f;
  const privateKey=crypto.createPrivateKey(f.privatePem),publicKey=crypto.createPublicKey(f.publicPem);
  check(privateKey.type==='private'&&publicKey.type==='public'&&privateKey.asymmetricKeyType===type,alg+' metadata');
  const jwkPrivate=crypto.createPrivateKey({key:f.privateJwk,format:'jwk'}),jwkPublic=crypto.createPublicKey({key:f.publicJwk,format:'jwk'});
  check(crypto.createPublicKey(privateKey).export({format:'pem',type:'spki'})===f.publicPem,alg+' public derivation');
  const opts=alg.startsWith('PS')?{padding:crypto.constants.RSA_PKCS1_PSS_PADDING,saltLength:32}:type==='ec'?{dsaEncoding:'ieee-p1363'}:{};
  const refSig=Buffer.from(f.signature,'base64');
  check(crypto.verify(hash,data,{key:jwkPublic,...opts},refSig),alg+' Node fixture verify');
  const sig=crypto.sign(hash,data,{key:jwkPrivate,...opts});
  check(crypto.verify(hash,data,{key:publicKey,...opts},sig),alg+' Node sign verify');
  check(!crypto.verify(hash,Buffer.from('tamper'),{key:publicKey,...opts},sig),alg+' tamper reject');
  const fmt=type==='rsa'?'pkcs1':type==='ec'?'sec1':'pkcs8';
  const der=privateKey.export({format:'der',type:fmt});check(crypto.createPrivateKey({key:der,format:'der',type:fmt}).equals(privateKey),alg+' DER key roundtrip');
  const exported=privateKey.export({format:'jwk'});check(exported.d===f.privateJwk.d,alg+' private JWK');
  const priv=await jose.importPKCS8(f.privatePem,alg),pub=await jose.importSPKI(f.publicPem,alg);
  const imported=await jose.importJWK(f.publicJwk,alg);
  const direct=await new jose.SignJWT({sub:'handle'}).setProtectedHeader({alg}).sign(privateKey);
  check((await jose.jwtVerify(direct,publicKey)).payload.sub==='handle',alg+' JOSE KeyObject');
  const token=await new jose.SignJWT({sub:'cavetto'}).setProtectedHeader({alg}).sign(priv);
  check((await jose.jwtVerify(token,pub,{algorithms:[alg]})).payload.sub==='cavetto',alg+' jose PEM');
  check((await jose.jwtVerify(token,imported,{algorithms:[alg]})).payload.sub==='cavetto',alg+' jose JWK');
  // A real Node-generated signature must verify through WebCrypto as well.
  const webAlg=alg==='RS256'?{name:'RSASSA-PKCS1-v1_5',hash:'SHA-256'}:alg==='PS256'?{name:'RSA-PSS',hash:'SHA-256',saltLength:32}:alg.startsWith('ES')?{name:'ECDSA',namedCurve:alg==='ES256'?'P-256':'P-384',hash:alg==='ES256'?'SHA-256':'SHA-384'}:{name:'Ed25519'};
  const wk=await subtle.importKey('jwk',f.privateJwk,webAlg,false,['sign']),wv=await subtle.importKey('jwk',f.publicJwk,webAlg,true,['verify']);
  check(await subtle.verify(webAlg,wv,refSig,data),alg+' Web Node fixture verify');
  await rejects(()=>subtle.exportKey('jwk',wk),alg+' nonextractable');
  await rejects(()=>subtle.verify(webAlg,wk,refSig,data),alg+' usage');
  check((await subtle.exportKey('jwk',wv)).kty===f.publicJwk.kty,alg+' Web JWK export');
  const ws=await subtle.sign(webAlg,wk,data);check(await subtle.verify(webAlg,wv,ws,data),alg+' Web sign');
  signatures[alg]=Buffer.from(ws).toString('base64');
  if(jwt&&alg!=='EdDSA'){
   const j=jwt.sign({sub:'cavetto'},privateKey,{algorithm:alg,noTimestamp:true});
   check(jwt.verify(j,publicKey,{algorithms:[alg]}).sub==='cavetto',alg+' jsonwebtoken');
  }
  if(type!=='ed25519'){
   const st=crypto.createSign(hash).update(data.subarray(0,7)).update(data.subarray(7));
   const ss=st.sign({key:privateKey,...opts});
   check(crypto.createVerify(hash).update(data).verify({key:publicKey,...opts},ss),alg+' streaming');
  }
  results.push(alg);
 }
 for(const alg of ['ES256','ES384','EdDSA']){
  const pair=await jose.generateKeyPair(alg,{extractable:true});
  const j=await new jose.SignJWT({sub:'generated'}).setProtectedHeader({alg}).sign(pair.privateKey);
  check((await jose.jwtVerify(j,pair.publicKey)).payload.sub==='generated',alg+' generate');
 }
 const nodePair=await new Promise((res,rej)=>crypto.generateKeyPair('ec',{namedCurve:'prime256v1'},(e,publicKey,privateKey)=>e?rej(e):res({publicKey,privateKey})));
 check(crypto.verify('sha256',data,nodePair.publicKey,crypto.sign('sha256',data,nodePair.privateKey)),'async Node keygen');
 const f=fixture.entries[0],key=await subtle.importKey('jwk',f.privateJwk,{name:'RSASSA-PKCS1-v1_5',hash:'SHA-256'},false,['sign']),pub=await subtle.importKey('jwk',f.publicJwk,{name:'RSASSA-PKCS1-v1_5',hash:'SHA-256'},true,['verify']);
 const a='RSASSA-PKCS1-v1_5',t=Date.now();
 const count=jwt?1000:16; // WASI has no background pool; bound synchronous RSA work.
 const signed=await Promise.all(Array.from({length:count},()=>subtle.sign(a,key,data)));
 const verified=await Promise.all(signed.map(s=>subtle.verify(a,pub,s,data)));
 check(verified.every(Boolean),'signature batch');
 const malformed={...fixture.entries[2].privateJwk,x:fixture.entries[3].privateJwk.x};
 await rejects(()=>subtle.importKey('jwk',malformed,{name:'ECDSA',namedCurve:'P-256'},true,['sign']),'malformed EC point');
 return {algorithms:results,signatures,concurrent:count,concurrent_ms:Date.now()-t,elapsed_ms:Date.now()-start,jsonwebtoken:!!jwt};
}
