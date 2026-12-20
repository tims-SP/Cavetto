// Node/WebCrypto argument and format adaptation. Private keys are Rust handles.
const {Writable}=require('stream');
const {received}=require('./argument-errors.ts');
module.exports=function makeAsymmetric({KeyObject,bytes,buffer,ab,sync,asyncOp,keyOp,error,invalid,dom,keyClean,adoptKey,webHash,keyInfo,integer,algo,keyDescription}){
 const records=new WeakMap();
 const constants=Object.freeze({RSA_PKCS1_PADDING:1,RSA_NO_PADDING:3,RSA_PKCS1_OAEP_PADDING:4,RSA_PKCS1_PSS_PADDING:6,RSA_PSS_SALTLEN_DIGEST:-1,RSA_PSS_SALTLEN_AUTO:-2,RSA_PSS_SALTLEN_MAX_SIGN:-2});
 // Node's legacy error properties remain part of the public API.
 function providerError(code,id,library,fn,reason){
  return Object.assign(error(code,`error:${id}:${library}:${fn}:${reason}`),{library,reason,function:fn});
 }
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
   if(!options||typeof options!=='object')throw invalid('The "options" argument must be of type object. Received '+require('util').inspect(options));
   const {format,type}=options;
   if(format==='raw-private'||format==='raw-public'){
    if(format!=='raw-'+this.type||!rawKinds.has(this.asymmetricKeyType))throw invalidKeyOption('format',format);
    if(options.cipher!==undefined||options.passphrase!==undefined)throw error('ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS','Raw keys do not support encryption.');
    return buffer(sync('asym.export',{id:info(this).id,format:'der',type:'raw'}));
   }
   if(!['pem','der','jwk'].includes(format))throw invalid('Invalid key format');
   if(format==='jwk'&&(options.cipher!==undefined||options.passphrase!==undefined)){
    throw error('ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS','The selected key encoding jwk does not support encryption.');
   }
   if(format==='jwk'&&this.asymmetricKeyType==='ec'){
    const curve=this.asymmetricKeyDetails.namedCurve;
    if(!['prime256v1','secp256k1','secp384r1','secp521r1'].includes(curve))
     throw error('ERR_CRYPTO_JWK_UNSUPPORTED_CURVE','Unsupported JWK EC curve: '+curve+'.');
   }
   if(options.passphrase!==undefined&&options.cipher===undefined){
    throw Object.assign(TypeError("The property 'options.cipher' is required when a passphrase is specified. Received undefined"),{code:'ERR_INVALID_ARG_VALUE'});
   }
   if((options.cipher!==undefined)!==(options.passphrase!==undefined))throw invalid('cipher and passphrase must be specified together');
   if(format!=='jwk'){
    const allowed=this.type==='public'?['pkcs1','spki']:['pkcs8','pkcs1','sec1'];
    if(!allowed.includes(type))throw Object.assign(new TypeError("The property 'options.type' is invalid. Received "+require('util').inspect(type)),{code:'ERR_INVALID_ARG_VALUE'});
   }
   const spec={id:info(this).id,format,type};
   if(options.passphrase!==undefined){
    if(typeof options.cipher!=='string')throw invalid('Invalid encryption cipher');
    spec.cipher=options.cipher.toLowerCase();
    spec.passphraseB64=buffer(bytes(options.passphrase)).toString("base64");
   }
   const v=buffer(sync('asym.export',spec));
   return format==='jwk'?JSON.parse(v.toString('utf8')):format==='pem'?v.toString('utf8'):v;
  }
  equals(other){if(!(other instanceof KeyObject))return super.equals(other);const d=info(other);if(!d||this.type!==d.type||this.asymmetricKeyType!==d.kind)return false;return sync('asym.equals',[info(this).id,d.id])}
 }
 const rawKinds=new Set(['ec','ed25519','ed448','x25519','x448']);
 function invalidKeyOption(name,value,path='key'){
  const message=`The property '${path}.${name}' is invalid. Received ${require('util').inspect(value)}`;
  return Object.assign(TypeError(message),{code:'ERR_INVALID_ARG_VALUE'});
 }
 function keyOptions(input){
  return input!==null&&typeof input==='object'&&!info(input)&&!ArrayBuffer.isView(input)&&!(input instanceof ArrayBuffer);
 }
 // Check JS arguments before asking the provider to decode key bytes.
 function prepareImport(input,type,path='key'){
  if(info(input)){
   if(type==='public'&&input.type==='public'){
    throw Object.assign(new TypeError('Invalid key object type public, expected private.'),{code:'ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE'});
   }
   if(type==='public')return ()=>new AsymmetricKey(sync('asym.public',[info(input).id]));
   throw invalid('Expected private key material');
  }
  let key=input,format='pem',encoding,passphrase;
  if(keyOptions(input)){
   ({key,format='pem',encoding,passphrase}=input);
   if(format==='raw-private'||format==='raw-public'){
    if(format!=='raw-'+type)throw invalidKeyOption('format',format,path);
    const kind=input.asymmetricKeyType;
    if(!rawKinds.has(kind))throw invalidKeyOption('asymmetricKeyType',kind,path);
    const {curve}=nodeGen(kind,input);
    const data=bytes(key,encoding);
    return ()=>new AsymmetricKey(sync('asym.import',{...nodeSpec(type,'raw'),curve},data));
   }
   if(!['pem','der','jwk'].includes(format))throw invalidKeyOption('format',format,path);
   if(format==='der'||(format==='pem'&&input.type!==undefined)){
    const encodingType=input.type;
    if(!['pkcs8','spki','pkcs1','sec1'].includes(encodingType)||
       (type==='private'&&encodingType==='spki'))throw invalidKeyOption('type',encodingType,path);
    if(format==='der')format=encodingType;
   }
  }
  if(format==='jwk'&&(key===null||typeof key!=='object')){
   throw invalid(`The "${path}.key" property must be of type object. Received ${received(key)}`);
  }
  if(format!=='jwk'&&typeof key!=='string'&&!ArrayBuffer.isView(key)&&!(key instanceof ArrayBuffer)&&
     !(typeof SharedArrayBuffer==='function'&&key instanceof SharedArrayBuffer)){
   const label=keyOptions(input)?`"${path}.key" property`:`"${path}" argument`;
   const kinds=type==='private'?'CryptoKey, or URL':'or CryptoKey';
   throw invalid(`The ${label} must be of type string or an instance of ArrayBuffer, Buffer, TypedArray, DataView, KeyObject, ${kinds}. Received ${received(key)}`);
  }
  const data=format==='jwk'?bytes(JSON.stringify(key)):bytes(key,encoding);
  let spec=nodeSpec(type,format);
  if(passphrase!==undefined)spec.passphraseB64=buffer(bytes(passphrase)).toString("base64");
  return ()=>decodeKey(spec,data,key,format);
 }
 function decodeKey(spec,data,key,format){
  try{return new AsymmetricKey(sync('asym.import',spec,data))}
  catch(e){
   if(format==='jwk'&&key?.kty==='EC'&&e.message==='ENOTSUP: EC curve'){
    if(typeof key.crv!=='string')throw error('ERR_CRYPTO_INVALID_JWK','Invalid JWK');
    throw error('ERR_CRYPTO_INVALID_CURVE','Invalid EC curve name');
   }
   if(e.message==='EINVAL: encrypted key requires passphrase')throw Object.assign(new TypeError('Passphrase required for encrypted key'),{code:'ERR_MISSING_PASSPHRASE'});
   if(format==='pem'&&e.message==='ERR_OUT_OF_RANGE: passphrase budget')throw error('ERR_OSSL_PEM_BAD_PASSWORD_READ','bad password read');
   if(e.code==='ERR_OSSL_BAD_DECRYPT')throw providerError('ERR_OSSL_EVP_BAD_DECRYPT','06065064','digital envelope routines','EVP_DecryptFinal_ex','bad decrypt');
   if(format==='jwk'&&(e.code==='ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE'||e.code==='EINVAL'||e.message==='ENOTSUP: JWK algorithm'))throw error('ERR_CRYPTO_INVALID_JWK','Invalid JWK');
   if(format==='pkcs1'&&e.code==='ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE')throw providerError('ERR_OSSL_ASN1_WRONG_TAG','0D0680A8','asn1 encoding routines','asn1_check_tlen','wrong tag');
   if(format==='pem'&&e.code==='ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE'&&e.message.includes('unsupported key encoding')){
    throw providerError('ERR_OSSL_PEM_NO_START_LINE','0909006C','PEM routines','get_name','no start line');
   }
   throw e;
  }
 }
 function createPrivateKey(k){return prepareImport(k,'private')()}
 function createPublicKey(k){return prepareImport(k,'public')()}
 function checkAlgorithm(h){
  if(typeof h!=='string')throw invalid('The "algorithm" argument must be of type string. Received '+received(h));
 }
 function hashName(h,stream=false){
  if(!stream&&h==null)return '';
  checkAlgorithm(h);
  const name=h.toLowerCase().replace(/^rsa-/,'').replaceAll('-','');
  if(!['sha1','sha256','sha384','sha512','sha3256','sha3384','sha3512'].includes(name)){
   throw Object.assign(TypeError(stream?'Invalid digest':'Invalid digest: '+h),{code:'ERR_CRYPTO_INVALID_DIGEST'});
  }
  return name;
 }
 function signatureBytes(value,name,enc){
  if(typeof value!=='string'&&!ArrayBuffer.isView(value)&&!(value instanceof ArrayBuffer)&&
     !(typeof SharedArrayBuffer==='function'&&value instanceof SharedArrayBuffer)){
   throw invalid(`The "${name}" argument must be of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView. Received ${received(value)}`);
  }
  return bytes(value,enc);
 }
 function params(hash,opts={}){
  for(const name of ['padding','saltLength']){
   const v=opts[name];
   if(v!==undefined&&(!Number.isInteger(v)||v<-2147483648||v>2147483647)){
    throw invalidKeyOption(name,v,'options');
   }
  }
  const padding=opts.padding??constants.RSA_PKCS1_PADDING;
  if(padding===constants.RSA_PKCS1_OAEP_PADDING){
   const e=providerError('ERR_OSSL_RSA_ILLEGAL_OR_UNSUPPORTED_PADDING_MODE','0408F08D','rsa routines','pkey_rsa_ctrl','illegal or unsupported padding mode');
   e.opensslErrorStack=[e.message];
   throw e;
  }
  if(![1,6].includes(padding))throw unsupported('RSA signature padding');
  const {dsaEncoding:encoding='der'}=opts;
  if(!['der','ieee-p1363'].includes(encoding))throw invalidKeyOption('dsaEncoding',encoding,'options');
  return {hash:hashName(hash),padding:padding===6?'pss':'pkcs1',salt:opts.saltLength??(padding===6?-2:undefined),encoding:encoding==='der'?'der':'p1363'};
 }
 function resolve(input,sign,path='key',verification){
  if(sign&&!input)throw error('ERR_CRYPTO_SIGN_KEY_REQUIRED','No key provided to sign');
  const wrapped=keyOptions(input);
  let opts=wrapped?input:{};
  const material=wrapped?input.key:input;
  const load=info(material)?()=>material:prepareImport(input,sign?'private':'public',path);
  const signature=verification?signatureBytes(verification.sig,'signature',verification.enc):undefined;
  const key=load();
  if(sign&&key.type!=='private'){
   throw Object.assign(TypeError(`Invalid key object type ${key.type}, expected private.`),{code:'ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE'});
  }
  if(info(key)?.kind==='rsa-pss'&&opts.padding===undefined)opts={...opts,padding:constants.RSA_PKCS1_PSS_PADDING};
  return {key,opts,signature};
 }
 function agreementOnly(kind){return kind==='x25519'||kind==='x448'||kind==='dh'}
 function unsupportedKeyType(){
  return error('ERR_OSSL_EVP_OPERATION_NOT_SUPPORTED_FOR_THIS_KEYTYPE','operation not supported for this keytype');
 }
 function one(op,hash,data,k,sig,cb){
  if(hash!=null)checkAlgorithm(hash);
  if(cb!==undefined&&typeof cb!=='function')throw invalid('The "callback" argument must be of type function. Received '+received(cb));
  const a=signatureBytes(data,'data');
  const signing=op==='asym.sign';
  const {key,opts,signature:b}=resolve(k,signing,'key',signing?undefined:{sig});
  const p=params(hash,opts),d=info(key);
  const convert=v=>signing?buffer(v):v;
  if(cb!==undefined){
   // Incompatible key types are job failures, not argument errors. Node
   // delivers the provider message as a single Error without a code.
   keyOp(d.id,signing?'sign':'verify',op,p,a,b).then(v=>cb(null,convert(v)),e=>{
    if(agreementOnly(d.kind)&&e.code==='ENOTSUP')return cb(new Error(e.message.replace(/^ENOTSUP: /,'')));
    cb(e);
   });
   return;
  }
  if(agreementOnly(d.kind))throw unsupportedKeyType();
  return convert(sync(op,{id:d.id,params:p},a,b));
 }
 const sign=(h,v,k,cb)=>one('asym.sign',h,v,k,undefined,cb);
 const verify=(h,v,k,s,cb)=>one('asym.verify',h,v,k,s,cb);
 function oaepHashName(h){
  if(h===undefined)return 'sha1';
  if(typeof h!=='string')throw invalid('oaepHash must be a string');
  const name=h.toLowerCase().replaceAll('-','');
  if(!['sha1','sha256','sha384','sha512','sha3256','sha3384','sha3512'].includes(name))throw unsupported('Unsupported OAEP digest');
  return name;
 }
 function encryptParams(opts){
  const padding=opts.padding??constants.RSA_PKCS1_OAEP_PADDING;
  if(padding!==constants.RSA_PKCS1_OAEP_PADDING)throw unsupported('Only RSA_PKCS1_OAEP_PADDING is supported');
  const p={padding:'oaep',hash:oaepHashName(opts.oaepHash)};
  if(opts.mgf1Hash!==undefined){
   if(typeof opts.mgf1Hash!=='string')throw invalid('mgf1Hash must be a string');
   p.mgf1Hash=opts.mgf1Hash.toLowerCase().replaceAll('-','');
   if(!['sha1','sha256','sha384','sha512','sha3256','sha3384','sha3512'].includes(p.mgf1Hash))throw error('ERR_OSSL_EVP_INVALID_DIGEST','Unknown MGF1 digest');
  }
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
  const source=opts.key!==undefined?opts:k;
  const key=info(k)?k:(encrypting?createPublicKey(source):createPrivateKey(source));
  const d=info(key);
  if(d.kind==='rsa-pss')throw unsupported('operation not supported for this keytype');
  if(d.kind!=='rsa')throw error('ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE','RSA key required');
  if(!encrypting&&d.type!=='private')throw invalid('Private key required');
  return buffer(sync(op,{id:d.id,params:encryptParams(opts)},bytes(data,opts.encoding)));
 }
 function recover(op,credentials,data){
  const {key,opts}=resolve(credentials,op==='asym.privateEncrypt');
  if(opts.padding!==undefined&&opts.padding!==constants.RSA_PKCS1_PADDING)throw unsupported('Expected RSA_PKCS1_PADDING');
  return buffer(sync(op,[info(key).id],bytes(data,opts.encoding)));
 }
 const privateEncrypt=(k,d)=>recover('asym.privateEncrypt',k,d);
 const publicDecrypt=(k,d)=>recover('asym.publicDecrypt',k,d);
 const publicEncrypt=(k,d,o)=>encryptOne('asym.encrypt',k,d,o);
 const privateDecrypt=(k,d,o)=>encryptOne('asym.decrypt',k,d,o);
 const sigClean=typeof FinalizationRegistry==='function'?new FinalizationRegistry(id=>{try{sync('sig.drop',[id])}catch{}}):null;
 class Signature extends Writable {
  #id;#hash;#sign;
  constructor(h,sign,opts){
   const digest=hashName(h,true);
   super({...opts,autoDestroy:false});
   this.#hash=digest;this.#sign=sign;this.#id=sync('sig.new');
   sigClean?.register(this,this.#id,this);
  }
  #ensureActive(){
   if(!this.#id)throw error('ERR_CRYPTO_INVALID_STATE','Not initialised');
  }
  update(v,enc){
   if(typeof v==='string'){
    if(typeof enc==='string'&&enc.toLowerCase()==='hex'&&v.length%2){
     throw Object.assign(TypeError(`The argument 'encoding' is invalid for data of length ${v.length}. Received '${enc}'`),{code:'ERR_INVALID_ARG_VALUE'});
    }
   }else if(!ArrayBuffer.isView(v)){
    throw invalid('The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received '+received(v));
   }
   this.#ensureActive();
   sync('sig.update',[this.#id],bytes(v,enc));
   return this;
  }
  _write(v,enc,cb){this.update(v,enc);cb()}
  _destroy(e,cb){if(this.#id){sync('sig.drop',[this.#id]);this.#id=0;sigClean?.unregister(this)}cb(e)}
  #finish(k,sig,enc){
   const {key,opts,signature}=this.#sign?resolve(k,true,'privateKey'):resolve(k,false,'key',{sig,enc});
   const p=params(this.#hash,opts);
   this.#ensureActive();
   // Node rejects one-shot-only keys before consuming the stream. A
   // key-agreement operation fails at finalization and consumes the state.
   const kind=info(key).kind;
   if(kind==='ed25519'||kind==='ed448')throw error('ERR_CRYPTO_UNSUPPORTED_OPERATION','Unsupported crypto operation');
   const id=this.#id;
   this.#id=0;sigClean?.unregister(this);
   if(agreementOnly(kind)){
    sync('sig.drop',[id]);
    throw unsupportedKeyType();
   }
   return sync('sig.finish',[id,this.#sign?'asym.sign':'asym.verify',info(key).id,p],signature);
  }
  sign(k,enc){if(!this.#sign)throw invalid('Expected Sign');const v=buffer(this.#finish(k));return enc&&enc!=='buffer'?v.toString(enc):v}
  verify(k,sig,enc){if(this.#sign)throw invalid('Expected Verify');return this.#finish(k,sig,enc)}
 }
 function rsaParams(bits,exp){
  if(!Number.isSafeInteger(bits)||bits<2048||bits>4096)throw error('ERR_OUT_OF_RANGE','RSA modulusLength must be 2048-4096');
  let pe=exp??65537;
  if(pe instanceof Uint8Array){let n=0;for(const b of pe)n=n*256+b;pe=n}
  if(!Number.isSafeInteger(pe)||pe<3||pe>0xffffffff||pe%2===0)throw error('ERR_OUT_OF_RANGE','Invalid RSA publicExponent');
  return {modulusLength:bits,publicExponent:pe};
 }
 function nodeGen(type,opts){
  if(type==='rsa-pss'){
   const spec={...nodeSpec('any','pkcs8'),...rsaParams(opts?.modulusLength,opts?.publicExponent)};
   const hash=hashName(opts.hashAlgorithm),mgf=hashName(opts.mgf1HashAlgorithm??hash);
   if(!['sha256','sha384','sha512'].includes(hash)||hash!==mgf)throw unsupported('RSA-PSS requires matching SHA-2 and MGF1 digests');
   spec.pss={hash,saltLength:integer(opts.saltLength??Number(hash.slice(3))/8,0,255)};
   return spec;
  }
  if(type==='rsa')return {...nodeSpec('any','pkcs8'),...rsaParams(opts?.modulusLength??2048,opts?.publicExponent)};
  let curve;if(type==='ec')curve=({brainpoolP256r1:'brainpoolP256r1','prime256v1':'P-256','secp256r1':'P-256','P-256':'P-256','secp384r1':'P-384','P-384':'P-384','secp256k1':'secp256k1','secp521r1':'P-521','P-521':'P-521'})[opts?.namedCurve];else if(type==='ed25519')curve='Ed25519';else if(type==='x25519')curve='X25519';
  else if(type==='ed448')curve='Ed448';else if(type==='x448')curve='X448';
  if(!curve)throw Object.assign(new TypeError("The argument 'type' must be a supported key type. Received "+require('util').inspect(type)),{code:'ERR_INVALID_ARG_VALUE'});
  return {...nodeSpec('any','pkcs8'),curve};
 }
 function nodePair(pair,opts){const pub=new AsymmetricKey(pair.publicKey),priv=new AsymmetricKey(pair.privateKey);return {publicKey:opts?.publicKeyEncoding?pub.export(opts.publicKeyEncoding):pub,privateKey:opts?.privateKeyEncoding?priv.export(opts.privateKeyEncoding):priv}}
 function generateKeyPairSync(type,opts){return nodePair(sync('asym.generate',nodeGen(type,opts)),opts)}
 function generateKeyPair(type,opts,cb){if(typeof opts==='function'){cb=opts;opts=undefined}if(typeof cb!=='function')throw invalid('callback');asyncOp('asym.generate',nodeGen(type,opts)).then(p=>{let pair;try{pair=nodePair(p,opts)}catch(e){cb(e);return}cb(null,pair.publicKey,pair.privateKey)},cb)}
 const name=a=>(typeof a==='string'?a:a?.name)?.toUpperCase();
 const isAsym=a=>['RSASSA-PKCS1-V1_5','RSA-PSS','RSA-OAEP','ECDSA','ED25519','ED448','ECDH','X25519','X448'].includes(name(a));
 const canonical=n=>n==='RSASSA-PKCS1-V1_5'?'RSASSA-PKCS1-v1_5':n==='ED25519'?'Ed25519':n==='ED448'?'Ed448':n;
 function rsaHash(hash){
  const id=name(hash);
  if(/^SHA3-(256|384|512)$/.test(id))return id.toLowerCase().replace('-','');
  return webHash(hash).toLowerCase().replace('-','');
 }
 function webSpec(a,extractable,usages,type,format){
  const algorithm=name(a);if(!isAsym(a))throw dom('NotSupportedError','Unsupported algorithm');
  const allowed=algorithm==='RSA-OAEP'?['encrypt','decrypt','wrapKey','unwrapKey']:['ECDH','X25519','X448'].includes(algorithm)?['deriveBits','deriveKey']:['sign','verify'];
  if(!Array.isArray(usages)||usages.some(u=>!allowed.includes(u)))throw dom('SyntaxError','Unsupported key usage');
  if(type!=='any'){
   const privateOps=['sign','decrypt','unwrapKey','deriveBits','deriveKey'];
   if(usages.some(u=>privateOps.includes(u)!==(type==='private'))||
      (type==='private'&&!usages.length&&algorithm!=='RSA-OAEP'))throw dom('SyntaxError','Unsupported key usage');
  }
  const spec={algorithm,type,format,extractable:!!extractable,usages:[...new Set(usages)]};
  if(algorithm==='ECDSA'){if(!['P-256','P-384','P-521'].includes(a.namedCurve))throw dom('NotSupportedError','Unsupported curve');spec.curve=a.namedCurve}
  else if(algorithm==='ECDH'){if(!['P-256','P-384','P-521'].includes(a.namedCurve))throw dom('NotSupportedError','Unsupported curve');spec.curve=a.namedCurve}
  else if(algorithm==='X25519'||algorithm==='X448')spec.curve=algorithm;
  else if(algorithm==='ED25519'||algorithm==='ED448')spec.curve=canonical(algorithm);
  else if(algorithm==='RSA-OAEP'){Object.assign(spec,rsaParams(a.modulusLength??2048,a.publicExponent));spec.hash=rsaHash(a.hash)}
  else spec.hash=rsaHash(a.hash);
  return spec;
 }
 function publicExponent(n){const out=[];while(n){out.unshift(n%256);n=Math.floor(n/256)}return Uint8Array.from(out)}
 function webAdopt(d,spec,usages=spec.usages,extractable=spec.extractable){
  const algorithm={name:canonical(spec.algorithm)};
  if(spec.algorithm==='ECDSA')algorithm.namedCurve=spec.curve;
  if(spec.algorithm==='ECDH'){algorithm.name='ECDH';algorithm.namedCurve=spec.curve}
  if(spec.algorithm==='X25519')algorithm.name='X25519';
  if(d.kind==='rsa'){algorithm.modulusLength=d.details.modulusLength;algorithm.publicExponent=publicExponent(d.details.publicExponent);algorithm.hash={name:spec.hash.length===7?'SHA3-'+spec.hash.slice(4):'SHA-'+spec.hash.slice(3)}}
  return adoptKey(d.id,{type:d.type,algorithm,usages,extractable})
 }
 function webImport(fmt,key,a,extractable,usages){
  if(!['raw','jwk','pkcs8','spki'].includes(fmt))throw dom('NotSupportedError','Invalid key format');
  const type=fmt==='pkcs8'||fmt==='jwk'&&key?.d!==undefined?'private':'public';
  if(type==='private'&&usages?.length===0)throw dom('SyntaxError','Usages cannot be empty when importing a private key.');
  const spec=webSpec(a,extractable,usages,type,fmt);
  if(fmt==='jwk'&&Array.isArray(key?.key_ops)&&new Set(key.key_ops).size!==key.key_ops.length)throw dom('DataError','Duplicate key operation');
  try{return webAdopt(sync('asym.import',spec,fmt==='jwk'?bytes(JSON.stringify(key)):bytes(key)),spec)}catch(e){
   const errors={
    'EINVAL: key algorithm mismatch':'Invalid key type',
    'EINVAL: JWK parameter':'Invalid keyData',
    'EACCES: JWK use':'Invalid JWK "use" Parameter',
    'EACCES: JWK nonextractable':'Invalid JWK "ext" Parameter',
    'EACCES: JWK key usage':'Key operations and usage mismatch',
    'EINVAL: JWK algorithm mismatch':'JWK "alg" does not match the requested algorithm',
   };
   throw dom('DataError',errors[e.message]??e.message);
  }
 }
 function webPublic(k,usages){
  if(k.type!=='private')throw dom('InvalidAccessError','A private key is required');
  const spec=webSpec(k.algorithm,true,usages,'public','handle');
  const desc=sync('asym.web_public',[k.id,spec.usages]);
  return webAdopt(desc,spec);
 }
 function webExport(fmt,k){
  if(!['raw','spki','pkcs8','jwk'].includes(fmt))throw dom('NotSupportedError','Unsupported export');
  const data=sync('asym.export',{id:k.id,format:fmt==='jwk'?'jwk':'der',type:fmt});
  if(fmt!=='jwk')return ab(data);
  const jwk={...JSON.parse(buffer(data).toString('utf8')),key_ops:[...k.usages],ext:k.extractable};
  if(jwk.kty==='RSA'&&k.algorithm.hash.name.startsWith('SHA-')){
   const bits=k.algorithm.hash.name.slice(4);
   jwk.alg=k.algorithm.name==='RSA-OAEP'?(bits==='1'?'RSA-OAEP':'RSA-OAEP-'+bits):
    (k.algorithm.name==='RSA-PSS'?'PS':'RS')+bits;
  }
  return jwk;
 }
 function requiredOption(field,value,dictionary){
  if(value===undefined){
   throw Object.assign(TypeError(`Failed to normalize algorithm: passed algorithm cannot be converted to '${dictionary}' because '${field}' is required in '${dictionary}'.`),{code:'ERR_MISSING_OPTION'});
  }
  return value;
 }
 function webParams(a,k){
  const n=name(a);
  if(!['HMAC','KMAC128','KMAC256','ECDSA','ED25519','ED448','RSA-PSS','RSASSA-PKCS1-V1_5'].includes(n))
   throw dom('NotSupportedError','Unrecognized algorithm name');
  if(n==='ED448'&&a.context!==undefined){
   const context=bytes(a.context);
   if(context.length>255)throw dom('OperationError','ContextParams.context must be at most 255 bytes');
   if(context.length)throw dom('NotSupportedError','Ed448 nonempty context unsupported');
  }
  const hash=n==='ECDSA'?name(requiredOption('hash',a.hash,'EcdsaParams')):k.algorithm.hash?.name;
  if(n==='ECDSA'&&!/^(SHA-1|SHA3?-(256|384|512))$/.test(hash))
   throw dom('NotSupportedError','Unrecognized algorithm name');
  const params={hash:hash?.toLowerCase().replace('-','')??'',padding:n==='RSA-PSS'?'pss':'pkcs1',encoding:'p1363'};
  if(n==='RSA-PSS'){
   const value=requiredOption('saltLength',a.saltLength,'RsaPssParams');
   const salt=Math.trunc(+value);
   if(!Number.isFinite(salt)||salt<0||salt>0xffffffff)
    throw TypeError('Failed to normalize algorithm: saltLength in passed algorithm is outside the expected range of 0 to 4294967295.');
   params.salt=salt;
  }
  return {algorithm:n,params};
 }
 function oversizedSalt(p,k){
  if(p.padding!=='pss')return false;
  const hLen=Number(k.algorithm.hash.name.split('-')[1])/8;
  const emLen=Math.ceil((k.algorithm.modulusLength-1)/8);
  return p.salt>emLen-hLen-2;
 }
 async function webSign({params:p},k,v){
  if(oversizedSalt(p,k))throw dom('OperationError','The operation failed for an operation-specific reason');
  return keyOp(k.id,'sign','asym.sign',p,v);
 }
 async function webVerify({params:p},k,s,v){
  if(oversizedSalt(p,k))return false;
  return keyOp(k.id,'verify','asym.verify',p,v,s);
 }
 async function webGenerate(a,extractable,usages){
  let spec;
  try{spec=webSpec(a,extractable,usages,'any','pkcs8')}
  catch(e){if(e.code==='ERR_OUT_OF_RANGE')throw dom('OperationError',e.message);throw e}
  if(['ECDH','X25519','X448'].includes(spec.algorithm)){
   if(!spec.usages.length)throw dom('SyntaxError','Private key requires derive usage');
   let pair;try{pair=await asyncOp('asym.generate',spec)}catch(e){throw dom('OperationError',e.message)}
   return {privateKey:webAdopt(pair.privateKey,spec,spec.usages,!!extractable),publicKey:webAdopt(pair.publicKey,spec,[],true)};
  }
  if(spec.algorithm==='RSA-OAEP'){
   let pair;try{pair=await asyncOp('asym.generate',spec)}catch(e){throw dom('OperationError',e.message)}
   return {privateKey:webAdopt(pair.privateKey,spec,spec.usages.filter(u=>u==='decrypt'||u==='unwrapKey'),!!extractable),publicKey:webAdopt(pair.publicKey,spec,spec.usages.filter(u=>u==='encrypt'||u==='wrapKey'),true)};
  }
  if(spec.algorithm==='RSA-PSS'||spec.algorithm==='RSASSA-PKCS1-V1_5'){
   try{Object.assign(spec,rsaParams(a.modulusLength,a.publicExponent))}
   catch(e){throw dom('OperationError',e.message)}
  }else if(!spec.curve)throw dom('NotSupportedError','Key generation unsupported');
  if(!spec.usages.includes('sign'))throw dom('SyntaxError','Private key requires sign usage');
  let pair;
  try{pair=await asyncOp('asym.generate',spec)}catch(e){throw dom('OperationError',e.message)}
  return {privateKey:webAdopt(pair.privateKey,spec,['sign']),publicKey:webAdopt(pair.publicKey,spec,spec.usages.filter(u=>u==='verify'),true)};
 }
 function peerRaw(p,info){
  const peer=keyInfo(p);
  if(peer.type!=='public')throw dom('InvalidAccessError','Public key required');
  if(info.algorithm.name==='ECDH'){
   if(peer.algorithm.name!=='ECDH'||peer.algorithm.namedCurve!==info.algorithm.namedCurve)throw dom('InvalidAccessError','ECDH curve mismatch');
  }else if(peer.algorithm.name!==info.algorithm.name)throw dom('InvalidAccessError','Key algorithm mismatch');
  return new Uint8Array(ab(sync('asym.export',{id:peer.id,format:'der',type:'raw',internal:true})));
 }
 const curveBytes=curve=>curve==='X448'?56:curve==='P-521'?66:curve==='P-384'?48:32;
 function curveName(info){return info.algorithm.name==='ECDH'?info.algorithm.namedCurve:info.algorithm.name}
 async function webDeriveBits(p,k,bits,info){
  if(typeof bits!=='number'||!Number.isSafeInteger(bits)||bits<=0)throw dom('OperationError','Invalid derive bit length');
  const max=curveBytes(curveName(info))*8;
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
  else if(name==='HMAC'){bits=a.length!==undefined?integer(a.length,8,4096):(curveBytes(curveName(info))*8);if(bits%8!==0)throw dom('DataError','Invalid key length')}
  else throw dom('NotSupportedError','Unsupported derived key algorithm');
  const description=keyDescription(bits/8,a,extractable,usages);
  const peer=peerRaw(p,info);let id;
  try{id=await keyOp(info.id,'deriveKey','asym.derive',{curve:curveName(info),length:bits/8},peer,undefined,undefined,undefined,description.args)}catch(e){throw dom('OperationError',e.message)}
  return adoptKey(id,description);
 }
 class ECDH{
  #curve;#priv=0;#pub=0;
  constructor(curve){
   const c=({prime256v1:'P-256',secp256r1:'P-256','P-256':'P-256',secp384r1:'P-384','P-384':'P-384','secp256k1':'secp256k1','secp521r1':'P-521','P-521':'P-521'})[curve];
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
   const full=curveBytes(this.#curve);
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
  if(!['ec','x25519','x448'].includes(priv.kind)||priv.kind!==pub.kind||priv.curve!==pub.curve)throw error('ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE','Matching EC, X25519 or X448 key pair required');
  const curve=priv.curve,full=curveBytes(curve);
  const run=()=>buffer(sync('asym.derive',{id:priv.id,params:{curve,length:full}},new Uint8Array(ab(sync('asym.export',{id:pub.id,format:'der',type:'raw',internal:true})))));
  if(cb!==undefined){if(typeof cb!=='function')throw invalid('callback');keyOp(priv.id,'deriveBits','asym.derive',{curve,length:full},new Uint8Array(ab(sync('asym.export',{id:pub.id,format:'der',type:'raw',internal:true})))).then(v=>cb(null,buffer(v)),cb);return}
  return run();
 }
 class Sign extends Signature {constructor(hash,options){super(hash,true,options)}}
 class Verify extends Signature {constructor(hash,options){super(hash,false,options)}}
 const {callable}=require('./crypto-options.ts');
 return {workerId:k=>info(k)?.id,workerAdopt:(d,s)=>s.algorithm==='NODE'?new AsymmetricKey(d):webAdopt(d,s),isAsym,webImport,webExport,webPublic,webParams,webSign,webVerify,webGenerate,webDeriveBits,webDeriveKey,node:{createPrivateKey,createPublicKey,Sign:callable(Sign),Verify:callable(Verify),createSign:(h,o)=>new Sign(h,o),createVerify:(h,o)=>new Verify(h,o),sign,verify,publicEncrypt,privateDecrypt,privateEncrypt,publicDecrypt,generateKeyPair,generateKeyPairSync,createECDH,diffieHellman,getCurves:()=>["brainpoolP256r1","prime256v1","secp256k1","secp384r1","secp521r1"],constants}};
};
