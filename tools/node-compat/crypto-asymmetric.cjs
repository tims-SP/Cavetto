// Node/WebCrypto argument and format adaptation. Private keys are Rust handles.
const {Writable}=require('stream');
module.exports=function makeAsymmetric({KeyObject,bytes,buffer,ab,sync,asyncOp,keyOp,error,invalid,dom,keyClean,adoptKey,webHash,keyInfo,integer,algo,keyDescription}){
 const records=new WeakMap();
 const constants=Object.freeze({RSA_PKCS1_PADDING:1,RSA_PKCS1_OAEP_PADDING:4,RSA_PKCS1_PSS_PADDING:6,RSA_PSS_SALTLEN_DIGEST:-1,RSA_PSS_SALTLEN_AUTO:-2,RSA_PSS_SALTLEN_MAX_SIGN:-2});
 const unsupported=m=>error('ENOTSUP',m);
 const nodeSpec=(type,format)=>({algorithm:'NODE',type,format,extractable:true,usages:[]});
 const info=k=>records.get(k);
 class AsymmetricKey extends KeyObject{
  constructor(d){super();records.set(this,d);keyClean?.register(this,d.id,this)}
  get type(){return info(this).type}
  get symmetricKeySize(){return undefined}
  get asymmetricKeyType(){return info(this).kind}
  get asymmetricKeyDetails(){const d={...info(this).details};if(d.publicExponent!==undefined)d.publicExponent=BigInt(d.publicExponent);return d}
  toCryptoKey(a,extractable,usages){const spec=webSpec(a,extractable,usages,this.type,"handle");return webAdopt(sync("asym.toCryptoKey",{id:info(this).id,spec}),spec)}
  export(options){
   if(!options||typeof options!=='object')throw invalid('Key export options required');
   const {format,type}=options;if(!['pem','der','jwk'].includes(format))throw invalid('Invalid key format');
   if((options.cipher!==undefined)!==(options.passphrase!==undefined))throw invalid('cipher and passphrase must be specified together');
   const spec={id:info(this).id,format,type};
   if(options.passphrase!==undefined){
    if(format==='jwk')throw invalid('Encrypted JWK export is not supported');
    if(typeof options.cipher!=='string')throw invalid('Invalid encryption cipher');
    spec.cipher=options.cipher.toLowerCase();
    spec.passphraseB64=bytes(options.passphrase).toString("base64");
   }
   const v=buffer(sync('asym.export',spec));
   return format==='jwk'?JSON.parse(v.toString('utf8')):format==='pem'?v.toString('utf8'):v;
  }
  equals(other){const d=info(other);if(!d||this.type!==d.type||this.asymmetricKeyType!==d.kind)return false;return sync('asym.equals',[info(this).id,d.id])}
 }
 function importNode(input,type){
  if(info(input)){
   if(type==='public')return new AsymmetricKey(sync('asym.public',[info(input).id]));
   throw invalid('Expected private key material');
  }
  let key=input,format='pem',encoding,passphrase;
  if(input&&typeof input==='object'&&!ArrayBuffer.isView(input)&&!(input instanceof ArrayBuffer)){
   ({key,format='pem',encoding,passphrase}=input);
   if(format==='der'){format=input.type;if(!['pkcs8','spki','pkcs1','sec1'].includes(format))throw invalid('DER key type required')}
  }
  if(!['pem','pkcs8','spki','pkcs1','sec1','jwk'].includes(format))throw unsupported('Key format');
  const data=format==='jwk'?bytes(JSON.stringify(key)):bytes(key,encoding);
  let spec=nodeSpec(type,format);
  if(passphrase!==undefined)spec.passphraseB64=bytes(passphrase).toString("base64");
  return new AsymmetricKey(sync('asym.import',spec,data));
 }
 function createPrivateKey(k){return importNode(k,'private')}
 function createPublicKey(k){return importNode(k,'public')}
 function hashName(h){if(h===null||h===undefined)return '';if(typeof h!=='string')throw invalid('Signature digest');const name=h.toLowerCase().replace(/^rsa-/,'').replaceAll('-','');if(!['sha1','sha256','sha384','sha512'].includes(name))throw unsupported('Signature digest');return name}
 function params(hash,opts={}){
  const padding=opts.padding??constants.RSA_PKCS1_PADDING;
  if(![1,6].includes(padding))throw unsupported('RSA signature padding');
  const encoding=opts.dsaEncoding??'der';
  if(!['der','ieee-p1363'].includes(encoding))throw invalid('Signature encoding');
  return {hash:hashName(hash),padding:padding===6?'pss':'pkcs1',salt:opts.saltLength??(padding===6?-2:undefined),encoding:encoding==='der'?'der':'p1363'};
 }
 function resolve(k,sign){
  let opts={};if(k&&typeof k==='object'&&!info(k)&&!ArrayBuffer.isView(k)&&!(k instanceof ArrayBuffer)&&'key'in k){opts=k;k=k.key}
  const key=info(k)?k:sign?createPrivateKey(opts.key!==undefined?opts:k):createPublicKey(opts.key!==undefined?opts:k);
  if(sign&&key.type!=='private')throw invalid('Private key required');
  return {key,opts};
 }
 function one(op,hash,data,k,sig,cb){
  const signing=op==='asym.sign', {key,opts}=resolve(k,signing),p=params(hash,opts),d=info(key),a=bytes(data),b=signing?undefined:bytes(sig);
  const convert=v=>signing?buffer(v):v;
  if(cb!==undefined){if(typeof cb!=='function')throw invalid('callback');keyOp(d.id,signing?'sign':'verify',op,p,a,b).then(v=>cb(null,convert(v)),cb);return}
  return convert(sync(op,{id:d.id,params:p},a,b));
 }
 const sign=(h,v,k,cb)=>one('asym.sign',h,v,k,undefined,cb);
 const verify=(h,v,k,s,cb)=>one('asym.verify',h,v,k,s,cb);
 function oaepHashName(h){
  if(h===undefined)return 'sha1';
  if(typeof h!=='string')throw invalid('oaepHash must be a string');
  const name=h.toLowerCase().replaceAll('-','');
  if(!['sha1','sha256','sha384','sha512'].includes(name))throw unsupported('Unsupported OAEP digest');
  return name;
 }
 function encryptParams(opts){
  const padding=opts.padding??constants.RSA_PKCS1_OAEP_PADDING;
  if(padding!==constants.RSA_PKCS1_OAEP_PADDING)throw unsupported('Only RSA_PKCS1_OAEP_PADDING is supported');
  const p={padding:'oaep',hash:oaepHashName(opts.oaepHash)};
  if(opts.oaepLabel!==undefined){
   if(!ArrayBuffer.isView(opts.oaepLabel)&&!(opts.oaepLabel instanceof ArrayBuffer))throw invalid('oaepLabel must be an ArrayBuffer or TypedArray');
   const label=bytes(opts.oaepLabel);
   if(label.length>16*1024)throw error('ERR_OUT_OF_RANGE','OAEP label too long');
   if(label.length)p.label=buffer(label).toString('base64');
  }
  return p;
 }
 function encryptOne(op,credentials,data,options){
  let opts=options||{},k=credentials;
  if(k&&typeof k==='object'&&!info(k)&&!ArrayBuffer.isView(k)&&!(k instanceof ArrayBuffer)&&'key' in k){opts={...k,...(options||{})};k=k.key}
  if(opts===null||typeof opts!=='object')throw invalid('options must be an object');
  const encrypting=op==='asym.encrypt';
  const key=info(k)?k:(encrypting?createPublicKey(k):createPrivateKey(k));
  const d=info(key);
  if(d.kind!=='rsa')throw error('ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE','RSA key required');
  if(!encrypting&&d.type!=='private')throw invalid('Private key required');
  return buffer(sync(op,{id:d.id,params:encryptParams(opts)},bytes(data)));
 }
 const publicEncrypt=(k,d,o)=>encryptOne('asym.encrypt',k,d,o);
 const privateDecrypt=(k,d,o)=>encryptOne('asym.decrypt',k,d,o);
 const sigClean=typeof FinalizationRegistry==='function'?new FinalizationRegistry(id=>{try{sync('sig.drop',[id])}catch{}}):null;
 class Signature extends Writable {
  #id;#hash;#sign;
  constructor(h,sign,opts){super({...opts,autoDestroy:false});this.#hash=hashName(h);this.#sign=sign;this.#id=sync('sig.new');sigClean?.register(this,this.#id,this)}
  update(v,enc){if(!this.#id)throw invalid('Signature finalized');sync('sig.update',[this.#id],bytes(v,enc));return this}
  _write(v,enc,cb){try{this.update(v,enc);cb()}catch(e){cb(e)}}
  _destroy(e,cb){if(this.#id){sync('sig.drop',[this.#id]);this.#id=0;sigClean?.unregister(this)}cb(e)}
  #finish(k,sig){if(!this.#id)throw invalid('Signature finalized');const {key,opts}=resolve(k,this.#sign);const p=params(this.#hash,opts),id=this.#id;this.#id=0;sigClean?.unregister(this);return sync('sig.finish',[id,this.#sign?'asym.sign':'asym.verify',info(key).id,p],sig)}
  sign(k,enc){if(!this.#sign)throw invalid('Expected Sign');const v=buffer(this.#finish(k));return enc?v.toString(enc):v}
  verify(k,sig,enc){if(this.#sign)throw invalid('Expected Verify');return this.#finish(k,bytes(sig,enc))}
 }
 function rsaParams(bits,exp){
  if(!Number.isSafeInteger(bits)||bits<2048||bits>4096)throw error('ERR_OUT_OF_RANGE','RSA modulusLength must be 2048-4096');
  let pe=exp??65537;
  if(pe instanceof Uint8Array){let n=0;for(const b of pe)n=n*256+b;pe=n}
  if(!Number.isSafeInteger(pe)||pe<3||pe>0xffffffff||pe%2===0)throw error('ERR_OUT_OF_RANGE','Invalid RSA publicExponent');
  return {modulusLength:bits,publicExponent:pe};
 }
 function nodeGen(type,opts){
  if(type==='rsa')return {...nodeSpec('any','pkcs8'),...rsaParams(opts?.modulusLength??2048,opts?.publicExponent)};
  let curve;if(type==='ec')curve=({'prime256v1':'P-256','secp256r1':'P-256','P-256':'P-256','secp384r1':'P-384','P-384':'P-384'})[opts?.namedCurve];else if(type==='ed25519')curve='Ed25519';else if(type==='x25519')curve='X25519';
  if(!curve)throw unsupported('Only RSA, P-256, P-384 and Ed25519 key generation supported');
  return {...nodeSpec('any','pkcs8'),curve};
 }
 function nodePair(pair,opts){const pub=new AsymmetricKey(pair.publicKey),priv=new AsymmetricKey(pair.privateKey);return {publicKey:opts?.publicKeyEncoding?pub.export(opts.publicKeyEncoding):pub,privateKey:opts?.privateKeyEncoding?priv.export(opts.privateKeyEncoding):priv}}
 function generateKeyPairSync(type,opts){return nodePair(sync('asym.generate',nodeGen(type,opts)),opts)}
 function generateKeyPair(type,opts,cb){if(typeof opts==='function'){cb=opts;opts=undefined}if(typeof cb!=='function')throw invalid('callback');asyncOp('asym.generate',nodeGen(type,opts)).then(p=>{let pair;try{pair=nodePair(p,opts)}catch(e){cb(e);return}cb(null,pair.publicKey,pair.privateKey)},cb)}
 const name=a=>(typeof a==='string'?a:a?.name)?.toUpperCase();
 const isAsym=a=>['RSASSA-PKCS1-V1_5','RSA-PSS','RSA-OAEP','ECDSA','ED25519','ECDH','X25519'].includes(name(a));
 const canonical=n=>n==='RSASSA-PKCS1-V1_5'?'RSASSA-PKCS1-v1_5':n==='ED25519'?'Ed25519':n;
 function webSpec(a,extractable,usages,type,format){
  const algorithm=name(a);if(!isAsym(a))throw dom('NotSupportedError','Unsupported algorithm');
  const allowed=algorithm==='RSA-OAEP'?['encrypt','decrypt','wrapKey','unwrapKey']:['ECDH','X25519'].includes(algorithm)?['deriveBits','deriveKey']:['sign','verify'];
  if(!Array.isArray(usages)||usages.some(u=>!allowed.includes(u)))throw dom('SyntaxError','Invalid key usage');
  const spec={algorithm,type,format,extractable:!!extractable,usages:[...new Set(usages)]};
  if(algorithm==='ECDSA'){if(!['P-256','P-384'].includes(a.namedCurve))throw dom('NotSupportedError','Unsupported curve');spec.curve=a.namedCurve}
  else if(algorithm==='ECDH'){if(!['P-256','P-384'].includes(a.namedCurve))throw dom('NotSupportedError','Unsupported curve');spec.curve=a.namedCurve}
  else if(algorithm==='X25519')spec.curve='X25519';
  else if(algorithm==='ED25519')spec.curve='Ed25519';
  else if(algorithm==='RSA-OAEP'){Object.assign(spec,rsaParams(a.modulusLength??2048,a.publicExponent));spec.hash=webHash(a.hash).toLowerCase().replace('-','')}
  else spec.hash=webHash(a.hash).toLowerCase().replace('-','');
  return spec;
 }
 function publicExponent(n){const out=[];while(n){out.unshift(n%256);n=Math.floor(n/256)}return Uint8Array.from(out)}
 function webAdopt(d,spec,usages=spec.usages,extractable=spec.extractable){
  const algorithm={name:canonical(spec.algorithm)};
  if(spec.algorithm==='ECDSA')algorithm.namedCurve=spec.curve;
  if(spec.algorithm==='ECDH'){algorithm.name='ECDH';algorithm.namedCurve=spec.curve}
  if(spec.algorithm==='X25519')algorithm.name='X25519';
  if(d.kind==='rsa'){algorithm.modulusLength=d.details.modulusLength;algorithm.publicExponent=publicExponent(d.details.publicExponent);algorithm.hash={name:'SHA-'+spec.hash.slice(3)}}
  return adoptKey(d.id,{type:d.type,algorithm,usages,extractable})
 }
 function webImport(fmt,key,a,extractable,usages){
  if(!['raw','jwk','pkcs8','spki'].includes(fmt))throw dom('NotSupportedError','Invalid key format');
  const type=fmt==='pkcs8'||fmt==='jwk'&&key?.d!==undefined?'private':'public';
  const spec=webSpec(a,extractable,usages,type,fmt);
  try{return webAdopt(sync('asym.import',spec,fmt==='jwk'?bytes(JSON.stringify(key)):bytes(key)),spec)}catch(e){throw dom('DataError',e.message)}
 }
 function webExport(fmt,k){
  if(!['raw','spki','pkcs8','jwk'].includes(fmt))throw dom('NotSupportedError','Unsupported export');
  const data=sync('asym.export',{id:k.id,format:fmt==='jwk'?'jwk':'der',type:fmt});
  return fmt==='jwk'?{...JSON.parse(buffer(data).toString('utf8')),key_ops:[...k.usages],ext:k.extractable}:ab(data);
 }
 function webParams(a,k){
  const n=name(a);return {hash:n==='ECDSA'?webHash(a.hash).toLowerCase().replace('-',''):k.algorithm.hash?.name.toLowerCase().replace('-','')??'',padding:n==='RSA-PSS'?'pss':'pkcs1',salt:n==='RSA-PSS'?(Number.isSafeInteger(a?.saltLength)&&(a.saltLength>=-2)?a.saltLength:null):undefined,encoding:'p1363'};
 }
 async function webSign(a,k,v){return ab(await keyOp(k.id,'sign','asym.sign',webParams(a,k),bytes(v)))}
 async function webVerify(a,k,s,v){return keyOp(k.id,'verify','asym.verify',webParams(a,k),bytes(v),bytes(s))}
 async function webGenerate(a,extractable,usages){
  const spec=webSpec(a,extractable,usages,'any','pkcs8');
  if(spec.algorithm==='ECDH'||spec.algorithm==='X25519'){
   if(!spec.usages.length)throw dom('SyntaxError','Private key requires derive usage');
   let pair;try{pair=await asyncOp('asym.generate',spec)}catch(e){throw dom('OperationError',e.message)}
   return {privateKey:webAdopt(pair.privateKey,spec,spec.usages,!!extractable),publicKey:webAdopt(pair.publicKey,spec,[],true)};
  }
  if(spec.algorithm==='RSA-OAEP'){
   let pair;try{pair=await asyncOp('asym.generate',spec)}catch(e){throw dom('OperationError',e.message)}
   return {privateKey:webAdopt(pair.privateKey,spec,spec.usages.filter(u=>u==='decrypt'||u==='unwrapKey'),!!extractable),publicKey:webAdopt(pair.publicKey,spec,spec.usages.filter(u=>u==='encrypt'||u==='wrapKey'),true)};
  }
  if(!spec.curve)throw dom('NotSupportedError','Key generation unsupported');
  if(!spec.usages.includes('sign'))throw dom('SyntaxError','Private key requires sign usage');
  const pair=await asyncOp('asym.generate',spec);
  return {privateKey:webAdopt(pair.privateKey,spec,['sign']),publicKey:webAdopt(pair.publicKey,spec,spec.usages.filter(u=>u==='verify'),true)};
 }
 function peerRaw(p,info){
  const peer=keyInfo(p);
  if(peer.type!=='public')throw dom('InvalidAccessError','Public key required');
  if(info.algorithm.name==='ECDH'){
   if(peer.algorithm.name!=='ECDH'||peer.algorithm.namedCurve!==info.algorithm.namedCurve)throw dom('InvalidAccessError','ECDH curve mismatch');
  }else if(peer.algorithm.name!=='X25519')throw dom('InvalidAccessError','X25519 public key required');
  return new Uint8Array(ab(sync('asym.export',{id:peer.id,format:'der',type:'raw',internal:true})));
 }
 function curveName(info){return info.algorithm.name==='ECDH'?info.algorithm.namedCurve:'X25519'}
 async function webDeriveBits(p,k,bits,info){
  if(typeof bits!=='number'||!Number.isSafeInteger(bits)||bits<=0)throw dom('OperationError','Invalid derive bit length');
  const max=info.algorithm.name==='ECDH'&&info.algorithm.namedCurve==='P-384'?384:256;
  if(bits>max)throw dom('OperationError','Derive bit length exceeds curve size');
  const peer=peerRaw(p,info),need=Math.ceil(bits/8);
  let out;try{out=new Uint8Array(ab(await keyOp(info.id,'deriveBits','asym.derive',{curve:curveName(info),length:need},peer)))}catch(e){throw dom('OperationError',e.message)}
  if(bits%8)out[out.length-1]&=(0xff<<(8-(bits%8)))&0xff;
  return ab(out);
 }
 async function webDeriveKey(p,k,a,extractable,usages,info){
  const name=algo(a)?.toUpperCase();
  let bits;
  if(['AES-GCM','AES-CBC','AES-CTR'].includes(name)){const n=integer(a.length,8,4096);if(n%8!==0)throw dom('DataError','Invalid key length');bits=n}
  else if(name==='HMAC'){bits=a.length!==undefined?integer(a.length,8,4096):(info.algorithm.name==='ECDH'&&info.algorithm.namedCurve==='P-384'?384:256);if(bits%8!==0)throw dom('DataError','Invalid key length')}
  else throw dom('NotSupportedError','Unsupported derived key algorithm');
  const description=keyDescription(bits/8,a,extractable,usages);
  const peer=peerRaw(p,info);let id;
  try{id=await keyOp(info.id,'deriveKey','asym.derive',{curve:curveName(info),length:bits/8},peer,undefined,undefined,undefined,description.args)}catch(e){throw dom('OperationError',e.message)}
  return adoptKey(id,description);
 }
 class ECDH{
  #curve;#priv=0;#pub=0;
  constructor(curve){
   const c=({prime256v1:'P-256',secp256r1:'P-256','P-256':'P-256',secp384r1:'P-384','P-384':'P-384'})[curve];
   if(!c)throw error('ERR_CRYPTO_INVALID_CURVE','Invalid EC curve name');
   this.#curve=c;
  }
  #dropAll(){for(const id of [this.#priv,this.#pub])if(id){try{sync('key.drop',[id])}catch{}}this.#priv=this.#pub=0}
  #track(id){keyClean?.register(this,id);return id}
  #setPair(d){this.#dropAll();this.#priv=this.#track(d.privateKey.id);this.#pub=this.#track(d.publicKey.id)}
  generateKeys(encoding,format){
   const d=sync('asym.generate',{...nodeSpec('any','pkcs8'),curve:this.#curve});
   this.#setPair(d);
   return encoding?this.getPublicKey(encoding,format):this.getPublicKey();
  }
  setPrivateKey(key,encoding){const raw=bytes(key,encoding),d=sync('asym.import',{...nodeSpec('private','raw'),curve:this.#curve},raw);const pub=sync('asym.public',[d.id]);for(const id of [this.#priv,this.#pub])if(id)try{sync('key.drop',[id])}catch{}this.#priv=this.#track(d.id);this.#pub=this.#track(pub.id);return this}
  setPublicKey(key,encoding){const raw=bytes(key,encoding),d=sync('asym.import',{...nodeSpec('public','raw'),curve:this.#curve},raw);if(this.#pub)try{sync('key.drop',[this.#pub])}catch{}this.#pub=this.#track(d.id);return this}
  getPublicKey(encoding,format){
   if(!this.#pub)throw error('ERR_CRYPTO_OPERATION_FAILED','No keys generated');
   if(format!==undefined&&!['compressed','uncompressed','hybrid'].includes(format))throw invalid('Invalid public key format');
   const typ=format==='compressed'?'raw-compressed':'raw';
   const b=buffer(sync('asym.export',{id:this.#pub,format:'der',type:typ}));
   return encoding?b.toString(encoding):b;
  }
  getPrivateKey(encoding){if(!this.#priv)throw error('ERR_CRYPTO_OPERATION_FAILED','No keys generated');const b=buffer(sync('asym.export',{id:this.#priv,format:'der',type:'raw'}));return encoding?b.toString(encoding):b}
  computeSecret(other,inputEncoding,outputEncoding){
   if(!this.#priv)throw error('ERR_CRYPTO_OPERATION_FAILED','No keys generated');
   if(other===undefined)throw invalid('otherPublicKey required');
   const peer=typeof other==='string'?Buffer.from(other,inputEncoding):bytes(other);
   const full=this.#curve==='P-384'?48:32;
   let out;try{out=buffer(sync('asym.derive',{id:this.#priv,params:{curve:this.#curve,length:full}},bytes(peer)))}catch(e){throw error('ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE',e.message)}
   return outputEncoding?out.toString(outputEncoding):out;
  }
 }
 function createECDH(curve){return new ECDH(curve)}
 function diffieHellman(options,cb){
  if(!options||typeof options!=='object')throw invalid('options must be an object');
  const priv=info(options.privateKey),pub=info(options.publicKey);
  if(!priv||priv.type!=='private')throw invalid('Private key required');
  if(!pub||pub.type!=='public')throw invalid('Public key required');
  if(!['ec','x25519'].includes(priv.kind)||priv.kind!==pub.kind||priv.curve!==pub.curve)throw error('ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE','Matching EC or X25519 key pair required');
  const curve=priv.curve,full=curve==='P-384'?48:32;
  const run=()=>buffer(sync('asym.derive',{id:priv.id,params:{curve,length:full}},new Uint8Array(ab(sync('asym.export',{id:pub.id,format:'der',type:'raw',internal:true})))));
  if(cb!==undefined){if(typeof cb!=='function')throw invalid('callback');keyOp(priv.id,'deriveBits','asym.derive',{curve,length:full},new Uint8Array(ab(sync('asym.export',{id:pub.id,format:'der',type:'raw',internal:true})))).then(v=>cb(null,buffer(v)),cb);return}
  return run();
 }
 return {isAsym,webImport,webExport,webSign,webVerify,webGenerate,webDeriveBits,webDeriveKey,node:{createPrivateKey,createPublicKey,createSign:(h,o)=>new Signature(h,true,o),createVerify:(h,o)=>new Signature(h,false,o),sign,verify,publicEncrypt,privateDecrypt,generateKeyPair,generateKeyPairSync,createECDH,diffieHellman,getCurves:()=>["prime256v1","secp384r1"],constants}};
};
