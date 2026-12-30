// Node semantics in JS; cryptographic primitives and bounded jobs in Rust.
const {Buffer}=require('buffer'),{Transform}=require('stream'),{cryptoSync:sync,cryptoAsync:asyncOp,cryptoKeyAsync:keyOp}=require('./bridge.cjs');
const error=(code,message)=>Object.assign(new Error(message),{code});
const invalid=message=>Object.assign(new TypeError(message), {code: 'ERR_INVALID_ARG_TYPE'});
// Use intrinsic view metadata, not shadowable public properties. The host
// still rejects shared and detached backing buffers at the native boundary.
const typedProto=Object.getPrototypeOf(Uint8Array.prototype),intrinsic=(p,k)=>Function.call.bind(Object.getOwnPropertyDescriptor(p,k).get);
const typedBuffer=intrinsic(typedProto,'buffer'),typedOffset=intrinsic(typedProto,'byteOffset'),typedLength=intrinsic(typedProto,'byteLength'),typedName=intrinsic(typedProto,Symbol.toStringTag);
const dataBuffer=intrinsic(DataView.prototype,'buffer'),dataOffset=intrinsic(DataView.prototype,'byteOffset'),dataLength=intrinsic(DataView.prototype,'byteLength');
const abLength=intrinsic(ArrayBuffer.prototype,'byteLength'),isView=ArrayBuffer.isView,ByteView=Uint8Array;
const widths={Int8Array:1,Uint8Array:1,Uint8ClampedArray:1,Int16Array:2,Uint16Array:2,Float16Array:2,Int32Array:4,Uint32Array:4,Float32Array:4,Float64Array:8,BigInt64Array:8,BigUint64Array:8};
const Shared=globalThis.SharedArrayBuffer;
const sharedLength=typeof Shared==='function'?intrinsic(Shared.prototype,'byteLength'):null;
function shared(view){
 return sharedLength!==null && typedBuffer(view) instanceof Shared;
}
function viewInfo(v){
 if(isView(v)){const name=typedName(v);if(name!==undefined)return {view:new ByteView(typedBuffer(v),typedOffset(v),typedLength(v)),unit:widths[name]};return {view:new ByteView(dataBuffer(v),dataOffset(v),dataLength(v)),unit:1}}
 try{return {view:new ByteView(v,0,abLength(v)),unit:1}}catch{
   if(sharedLength)try{return {view:new ByteView(v,0,sharedLength(v)),unit:1}}catch{}
   throw invalid('Expected ArrayBuffer or byte view')
 }
}
function bytes(v,enc){
 if(typeof v==='string')return Buffer.from(v,enc);
 const {view}=viewInfo(v);
 // Never pass a shared backing store to a native borrowed slice.
 if(!shared(view))return view;
 integer(view.byteLength,0,8*1024*1024);
 return new ByteView(view);
}
const buffer=v=>Buffer.from(v.buffer,v.byteOffset,v.byteLength);
const ab=v=>v.byteOffset===0&&v.byteLength===v.buffer.byteLength?v.buffer:v.buffer.slice(v.byteOffset,v.byteOffset+v.byteLength);
const algo=a=>typeof a==='string'?a:a?.name;
const integer=(n,min,max)=>{if(!Number.isSafeInteger(n)||n<min||n>max)throw Object.assign(new RangeError('Invalid size or integer'),{code:'ERR_OUT_OF_RANGE'});return n};
const sizes = Object.freeze({sha1:20,sha224:28,sha256:32,sha384:48,sha512:64,md5:16,whirlpool:64,
  'sha3-224':28,'sha3-256':32,'sha3-384':48,'sha3-512':64,shake128:16,shake256:32});
const names=Object.keys(sizes);
const normalized=a=>{
 const name=algo(a)?.toLowerCase();
 const n=name?.startsWith('sha3-')?name:name?.replaceAll('-','');
 if(!names.includes(n))throw Object.assign(new TypeError('Invalid digest: '+String(a)),{code:'ERR_CRYPTO_INVALID_DIGEST'});
 return n;
};
const clean=typeof FinalizationRegistry==='function'?new FinalizationRegistry(id=>{try{sync('hash.drop',[id])}catch{}}):null;
const secrets=new WeakMap();
class KeyObject{
 static from(key){
  if(!keys.has(key))throw invalid('The "key" argument must be an instance of CryptoKey. Received '+require('./argument-errors.ts').received(key));
  const k=keyInfo(key);
  if(!k.extractable)throw dom('InvalidAccessError','key is not extractable');
  if(!k.type||k.type==='secret')return createSecretKey(sync('key.export',[k.id]));
  const type=k.type==='private'?'pkcs8':'spki';
  const der=sync('asym.export',{id:k.id,format:'der',type});
  const create=k.type==='private'?asymmetric.node.createPrivateKey:asymmetric.node.createPublicKey;
  return create({key:der,format:'der',type});
 }
 constructor(type,handle){
  if(new.target!==KeyObject)return;
  if(!['secret','public','private'].includes(type))throw Object.assign(TypeError("The argument 'type' is invalid. Received "+require('util').inspect(type)),{code:'ERR_INVALID_ARG_VALUE'});
  if(!handle||typeof handle!=='object')throw invalid('The "handle" argument must be of type object. Received '+require('./argument-errors.ts').received(handle));
  throw invalid('Expected a native key handle');
 }
 get type(){return 'secret'}
 get [Symbol.toStringTag](){return 'KeyObject'}
 get symmetricKeySize(){return secretInfo(this).length}
 export(options){
  const b=buffer(sync('key.export',[secretInfo(this).id]));
  if(options?.format==='jwk')return {kty:'oct',k:b.toString('base64').replaceAll('+','-').replaceAll('/','_').replace(/=+$/,'')};
  if(options?.format!==undefined&&options.format!=='buffer')throw invalid('Secret key format');
  return b
 }
 equals(other){
  if(!(other instanceof KeyObject))throw invalid('The "otherKeyObject" argument must be an instance of KeyObject. Received '+require('./argument-errors.ts').received(other));
  const a=secrets.get(this),b=secrets.get(other);
  return !!a&&!!b&&sync('key.equals',[a.id,b.id])
 }
 toCryptoKey(a,extractable,usages){const info=secretInfo(this),description=keyDescription(info.length,a,extractable,usages);return adoptKey(sync('key.alias',[info.id,description.args]),description)}
}
class SecretKey extends KeyObject{
 constructor(raw){super();const id=sync('key.import',['NODE-SECRET',true,['sign','verify','encrypt','decrypt','deriveBits'],raw.length],raw);secrets.set(this,{id,length:raw.length});keyClean?.register(this,id,this)}
}
function secretInfo(key){const v=secrets.get(key);if(!v)throw invalid('Invalid secret key');return v}
function createSecretKey(key,encoding){return new SecretKey(bytes(key,encoding))}
const copiedHash = Symbol('copied hash');
const kHandle=Symbol.for('cavetto.crypto.hashHandle');
class HashState extends Transform{
 #id;#hmac;#streamDigest;#algorithm;#outputLength;
 constructor(kind,key,opts){super(opts??undefined);this.#algorithm=kind===copiedHash?opts.algorithm:kind;this.#outputLength=opts?.outputLength;this.#hmac=key!==undefined;this.#id=kind===copiedHash?opts.id:(this.#hmac&&key instanceof KeyObject?sync('hmac.key.new',[secretInfo(key).id,normalized(kind)]):sync(this.#hmac?'hmac.new':'hash.new',[normalized(kind)],this.#hmac?bytes(key,opts?.encoding):undefined));clean?.register(this,this.#id,this);
  Object.defineProperty(this,kHandle,{writable:true,value:{
   update:data=>{sync('hash.update',[this.#id],data);return true}
  }});
 }
 update(v,enc){if(!this.#id)throw error('ERR_CRYPTO_HASH_FINALIZED','Digest already called');if(!this[kHandle].update(bytes(v,enc)))throw error('ERR_CRYPTO_HASH_UPDATE_FAILED','Hash update failed');return this}
 digest(enc){
   const encoding = enc ? String(enc) : "buffer";
   if (!this.#id && !this.#hmac && !this.#streamDigest) throw error("ERR_CRYPTO_HASH_FINALIZED", "Digest already called");
   const b = this.#id ? buffer(sync("hash.digest", [this.#id,this.#hmac?undefined:this.#outputLength])) : this.#streamDigest ?? Buffer.alloc(0);
   this.#streamDigest = undefined;
   this.#id = 0;
   clean?.unregister(this);
   return encoding === "buffer" ? b : b.toString(encoding);
 }
 copy(options){if(this.#hmac)throw error('ENOTSUP','HMAC copy unsupported');if(!this.#id)throw error('ERR_CRYPTO_HASH_FINALIZED','Digest already called');return new Hash(copiedHash,{source:this.#id,algorithm:this.#algorithm,outputLength:options?.outputLength})}
 _transform(v,enc,cb){try{this.update(v,enc);cb()}catch(e){cb(e)}}
 _flush(cb){
   try{
     const result=this.digest();
     if(!this.#hmac)this.#streamDigest=Buffer.from(result);
     this.push(result);cb();
   }catch(e){cb(e)}
 }
 _destroy(e,cb){if(this.#id){sync('hash.drop',[this.#id]);this.#id=0;clean?.unregister(this)}cb(e)}
}
class Hash extends HashState {
  constructor(algorithm, options) {
    const input=algorithm===copiedHash?options.algorithm:algorithm;
    if(typeof input!=='string')throw invalid('The "algorithm" argument must be of type string. Received '+received(input));
    let name;
    try{name=normalized(input)}catch{throw error('ERR_CRYPTO_INVALID_DIGEST','Digest method not supported')}
    const length=options?.outputLength;
    if(length!==undefined){
      if(typeof length!=='number')throw invalid('The "options.outputLength" property must be of type number');
      integer(length,0,8*1024*1024);
      if(!name.startsWith('shake')&&length!==sizes[name])throw error('ERR_OSSL_EVP_NOT_XOF_OR_INVALID_LENGTH','Invalid digest length');
    }
    if(algorithm===copiedHash)options.id=sync('hash.copy',[options.source]);
    super(algorithm, undefined, options);
  }
}
class Hmac extends HashState {
  constructor(algorithm, key, options) {
    if (typeof algorithm !== "string") {
      throw invalid('The "hmac" argument must be of type string. Received ' + String(algorithm));
    }
    if (key == null) throw invalid("Expected HMAC key");
    if (algorithm.toLowerCase() === "dss1") algorithm = "sha1";
    super(algorithm, key, options);
  }
}
const maxRandomSize = Math.min(require('buffer').kMaxLength, 0x7fffffff);
function rangeError(name, condition, value){
 const shown=Number.isInteger(value)&&Math.abs(value)>2**32
   ? String(value).replace(/\B(?=(\d{3})+(?!\d))/g,'_') : String(value);
 return Object.assign(new RangeError('The value of "'+name+'" is out of range. It must be '+condition+'. Received '+shown),{code:'ERR_OUT_OF_RANGE'});
}
function randomSize(value,name,limit){
 if(typeof value!=='number')throw invalid('The "'+name+'" argument must be of type number. Received '+received(value));
 if(!(value>=0 && value<=limit))throw rangeError(name,'>= 0 && <= '+limit,value);
 return Math.trunc(value);
}
function randomBytes(n,cb){
 n=randomSize(n,'size',maxRandomSize);
 integer(n,0,8*1024*1024);
 if(cb===undefined)return buffer(sync('random',[n]));
 if(typeof cb!=='function')throw invalid('callback');
 asyncOp('random',[n]).then(v=>cb(null,buffer(v)),cb);
}
function randomRange(input,offset=0,size){
 const {view,unit}=viewInfo(input);
 const count=view.length/unit;
 offset=randomSize(offset,'offset',count);
 size=size===undefined?count-offset:randomSize(size,'size',maxRandomSize);
 if(offset+size>count)throw rangeError('size + offset','<= '+count,offset+size);
 integer(size*unit,0,8*1024*1024);
 return view.subarray(offset*unit,(offset+size)*unit);
}
function randomFillSync(input,offset,size){
 const target=randomRange(input,offset,size);
 if(shared(target))target.set(sync('random',[target.length]));
 else sync('random.fill',[],target);
 return input;
}
function randomFill(input,offset,size,cb){
 if(typeof offset==='function'){cb=offset;offset=0;size=undefined}
 else if(typeof size==='function'){cb=size;size=undefined}
 if(typeof cb!=='function')throw invalid('callback');
 const target=randomRange(input,offset,size);
 asyncOp('random',[target.length]).then(data=>{
   try{target.set(data)}catch(e){cb(e);return}
   cb(null,input);
 },cb);
}
// A callable constructor is part of the legacy Certificate API.
function Certificate(){if(!(this instanceof Certificate))return new Certificate()}
function spkac(op,value,encoding){
 const data=bytes(value,encoding);
 integer(typedLength(data),0,0x7fffffff);
 const result=sync(op,[],data);
 return result instanceof Uint8Array?buffer(result):result;
}
function verifySpkac(value,encoding){return spkac("spkac.verify",value,encoding)}
function exportPublicKey(value,encoding){return spkac("spkac.public",value,encoding)}
function exportChallenge(value,encoding){return spkac("spkac.challenge",value,encoding)}
Object.assign(Certificate.prototype,{verifySpkac,exportPublicKey,exportChallenge});
Object.assign(Certificate,{exportChallenge,exportPublicKey,verifySpkac});
// The Rust host has no dedicated secure-heap pool. Match Node without --secure-heap.
function secureHeapUsed(){return {total:0,used:0,utilization:NaN,min:2}}
const {randomUUID,randomUUIDv7}=require("./crypto-uuid.ts").uuidGenerator(n=>sync('random',[n]));
const argon=require("./crypto-argon2.ts");
function argon2Sync(algorithm,parameters){
 return buffer(sync(...argon.parameters(algorithm,parameters,bytes)));
}
function argon2(algorithm,parameters,callback){
 const args=argon.parameters(algorithm,parameters,bytes);
 if(typeof callback!=="function")throw invalid('The "callback" argument must be of type function. Received '+received(callback));
 asyncOp(...args).then(v=>callback(null,buffer(v)),callback);
}
function randomInt(min,max,cb){
 const implicit=max===undefined||typeof max==='function';
 if(implicit){cb=max;max=min;min=0}
 for(const [name,n] of [['min',min],['max',max]]){
   if(!Number.isSafeInteger(n))throw invalid('The "'+name+'" argument must be a safe integer. Received '+received(n));
 }
 if(max<=min)throw rangeError('max','greater than the value of "min" ('+min+')',max);
 const range=max-min;
 if(range>2**48-1)throw rangeError(implicit?'max':'max - min','<= '+(2**48-1),range);
 const lim=2**48-(2**48%range);
 const draw=()=>{let n;do{n=randomBytes(6).readUIntBE(0,6)}while(n>=lim);return min+n%range};
 if(cb===undefined)return draw();
 if(typeof cb!=='function')throw invalid('callback');
 queueMicrotask(()=>{
  let value;
  try{value=draw()}catch(cause){cb(cause);return}
  cb(null,value);
 });
}
function timingSafeEqual(a,b){if(!ArrayBuffer.isView(a)&&!(a instanceof ArrayBuffer)||!ArrayBuffer.isView(b)&&!(b instanceof ArrayBuffer))throw invalid('buffer required');return sync('equal',[],bytes(a),bytes(b))}
const {received}=require('./argument-errors.ts');
function pbkdfArgs(i,n,a){
 for(const [name,value] of [['iterations',i],['keylen',n]]){
  if(typeof value!=='number')throw invalid('The "'+name+'" argument must be of type number. Received '+received(value));
  if(!Number.isInteger(value))throw Object.assign(new RangeError('The value of "'+name+'" is out of range. It must be an integer. Received '+value),{code:'ERR_OUT_OF_RANGE'});
 }
 if(typeof a!=='string')throw invalid('The "digest" argument must be of type string. Received '+received(a));
 return [normalized(a),integer(i,1,1000000),integer(n,0,512)];
}
function pbkdf2Sync(k,s,i,n,a){return buffer(sync('pbkdf2',pbkdfArgs(i,n,a),bytes(k),bytes(s)))}
function pbkdf2(k,s,i,n,a,cb){
 if(typeof a==='function'&&cb===undefined){cb=a;a=undefined}
 if(typeof cb!=='function')throw invalid('callback');
 asyncOp('pbkdf2',pbkdfArgs(i,n,a),bytes(k),bytes(s)).then(v=>cb(null,buffer(v)),cb)
}
function hkdfArgs(d,n){
 integer(n,0,require('buffer').kMaxLength);
 const name=normalized(d);
 if(name.startsWith('shake'))throw error('ERR_CRYPTO_INVALID_DIGEST','Unsupported HKDF digest');
 if(n>sizes[name]*255)throw error('ERR_CRYPTO_INVALID_KEYLEN','Invalid key length');
 return [name,n];
}
function hkdfInputs(d,k,s,i,n){
 if(typeof d!=='string')throw invalid('The "digest" argument must be of type string');
 const input=(value,name)=>{
   try{return bytes(value)}catch{throw invalid('The "' + name + '" argument must be a string or binary input')}
 };
 const key=k instanceof KeyObject?secretInfo(k):undefined;
 const raw=key?undefined:input(k,'ikm'),salt=input(s,'salt'),info=input(i,'info');
 if(typeof n!=='number')throw invalid('The "length" argument must be of type number');
 integer(info.byteLength,0,1024);
 return {p:hkdfArgs(d,n),key,raw,salt,info};
}
function hkdfSync(...args){
 const {p,key,raw,salt,info}=hkdfInputs(...args);
 return ab(key?sync('hkdf.key',[key.id,p],salt,info):sync('hkdf',p,raw,salt,info));
}
function hkdf(d,k,s,i,n,cb){
 const {p,key,raw,salt,info}=hkdfInputs(d,k,s,i,n);
 if(typeof cb!=='function')throw invalid('callback');
 (key?keyOp(key.id,'deriveBits','hkdf',p,undefined,salt,info):asyncOp('hkdf',p,raw,salt,info)).then(v=>cb(null,ab(v)),cb);
}
function scryptParams(options){
 if(options===undefined)options={};
 if(options===null||typeof options!=='object')throw invalid('options must be an object');
 const N=options.N??16384,r=options.r??8,p=options.p??1,maxmem=options.maxmem??32*1024*1024;
 integer(N,2,1<<20);if((N&(N-1))!==0)throw error('ERR_CRYPTO_INVALID_SCRYPT_PARAMS','N must be a power of two');
 integer(r,1,32);integer(p,1,16);integer(maxmem,0,Number.MAX_SAFE_INTEGER);
 if(128*N*r>maxmem)throw error('ERR_CRYPTO_INVALID_SCRYPT_PARAMS','memory limit exceeded');
 return [N,r,p];
}
function scryptArgs(len,options){integer(len,1,512);return [...scryptParams(options),len]}
function scryptSync(password,salt,keylen,options){const p=scryptArgs(keylen,options);return buffer(sync('scrypt',p,bytes(password),bytes(salt)))}
function scrypt(password,salt,keylen,options,cb){if(typeof options==='function'){cb=options;options=undefined}if(typeof cb!=='function')throw invalid('callback');const p=scryptArgs(keylen,options);asyncOp('scrypt',p,bytes(password),bytes(salt)).then(v=>cb(null,buffer(v)),cb)}
const keys=new WeakMap(),token={};
const keyClean=typeof FinalizationRegistry==='function'?new FinalizationRegistry(id=>{try{sync('key.drop',[id])}catch{}}):null;
class CryptoKey{
 constructor(t){if(t!==token)throw new TypeError('Illegal constructor')}
 get type(){return keyInfo(this).type??'secret'}
 get [Symbol.toStringTag](){return 'CryptoKey'}
 get algorithm(){const info=keyInfo(this);return info.visibleAlgorithm??=structuredAlgorithm(info.algorithm)}
 get extractable(){return keyInfo(this).extractable}
 get usages(){const info=keyInfo(this);return info.visibleUsages??=[...info.usages]}
}
function structuredAlgorithm(a){return {...a,...(a.hash?{hash:{...a.hash}}:{}),...(a.publicExponent?{publicExponent:Uint8Array.from(a.publicExponent)}:{})}}
function keyInfo(k){const info=keys.get(k);if(!info)throw invalid('Expected CryptoKey');return info}
function dom(name,message){return typeof DOMException==='function'?new DOMException(message,name):Object.assign(Error(message),{name})}
function webHash(a){const h=normalized(a);if(!['sha1','sha256','sha384','sha512'].includes(h))throw dom('NotSupportedError','Unsupported WebCrypto digest');return 'SHA-'+h.slice(3)}
function isKmac(name){return name==='KMAC128'||name==='KMAC256'}
function kmacBits(value){
 const n=Math.trunc(+value);
 if(!Number.isFinite(n)||n<0||n>0xffffffff)throw TypeError('KMAC length is outside the expected range');
 if(n<32||n%8)throw dom('NotSupportedError','Invalid key length');
 return n;
}
function keyDescription(length,alg,extractable,usages){
 if(!Array.isArray(usages)||usages.length===0)throw dom('SyntaxError','Key usages must not be empty');
 const name=algo(alg)?.toUpperCase();let canonical,allowed;
 if(name==='HMAC'){const hash=webHash(alg.hash);if(!length||alg.length!==undefined&&alg.length!==length*8)throw dom('DataError','Unsupported HMAC key length');canonical={name,hash:{name:hash},length:length*8};allowed=['sign','verify']}
 else if(isKmac(name)){
  const bits=typeof alg==='object'&&alg.length!==undefined?Math.trunc(+alg.length):length*8;
  if(Math.ceil(bits/8)!==length)throw dom('DataError','Invalid key length');
  canonical={name,length:kmacBits(bits)};allowed=['sign','verify'];
 }
 else if(argon.canonical(name)){
  canonical={name:argon.canonical(name)};
  if(extractable)throw dom('SyntaxError',canonical.name+' keys are not extractable');
  allowed=['deriveBits','deriveKey'];
 }
 else if(name==='PBKDF2'){if(extractable)throw dom('SyntaxError','PBKDF2 keys cannot be extracted');canonical={name};allowed=['deriveBits','deriveKey']}
 else if(name==='HKDF'){if(extractable)throw dom('SyntaxError','HKDF keys cannot be extracted');canonical={name};allowed=['deriveBits','deriveKey']}
 else if(name==='CHACHA20-POLY1305'){
  if(length!==32)throw dom('DataError','Invalid key length');
  canonical={name:'ChaCha20-Poly1305'};allowed=['encrypt','decrypt','wrapKey','unwrapKey'];
 }
 else if(['AES-GCM','AES-CBC','AES-CTR','AES-OCB'].includes(name)){if(![16,24,32].includes(length))throw dom('DataError','Unsupported AES key length');canonical={name,length:length*8};allowed=['encrypt','decrypt']}
 else throw dom('NotSupportedError','Unsupported key algorithm');
 if(usages.some(x=>!allowed.includes(x)))throw dom('SyntaxError','Unsupported key usage');
 const u=[...new Set(usages)];return {algorithm:canonical,extractable:!!extractable,usages:u,args:[name,!!extractable,u,length]};
}
function adoptKey(id,description){const k=new CryptoKey(token);keys.set(k,{id,type:description.type,algorithm:description.algorithm,extractable:description.extractable,usages:description.usages});keyClean?.register(k,id,k);return k}
function makeKey(raw,alg,extractable,usages,generatedLength){
 const description=keyDescription(generatedLength??raw.length,alg,extractable,usages);
 const id=generatedLength===undefined?sync('key.import',description.args,raw):sync('key.generate',description.args);
 return adoptKey(id,description);
}

function usable(k,a,usage){const info=keyInfo(k);if(info.algorithm.name.toUpperCase()!==algo(a)?.toUpperCase())throw dom('InvalidAccessError','Key algorithm mismatch');
 if(!info.usages.includes(usage))throw dom('InvalidAccessError','Unable to use this key to '+usage);return info}
const asymmetric=require("./crypto-asymmetric.cjs")({KeyObject,isCryptoKey:key=>keys.has(key),bytes,buffer,ab,sync,asyncOp,keyOp,error,invalid,dom,keyClean,adoptKey,webHash,keyInfo,integer,algo,keyDescription});
require('./worker-data.ts').registerWorkerKeys({
 id(value){
  const record=keys.get(value);
  return record&&(record.type==='private'||record.type==='public')?record.id:asymmetric.workerId(value);
 },
 adopt([desc,spec]){return asymmetric.workerAdopt(desc,spec)}
});
const {readSecret,writeSecret}=require("./secret-jwk.ts");
// A same-realm CryptoKey clone shares an opaque lease. Keep the original
// owner alive so the registered finalizer releases this handle exactly once.
if (!__CAVETTO_WEB__ && typeof globalThis.structuredClone==='function'){
 const nativeClone=globalThis.structuredClone;
 globalThis.structuredClone=function structuredClone(value,options){
  const record=keys.get(value);
  if(!record)return nativeClone(value,options);
  if(options!==undefined)nativeClone(null,options);
  const cloned=new CryptoKey(token);
  keys.set(cloned,{id:record.id,type:record.type,algorithm:structuredAlgorithm(record.algorithm),
   extractable:record.extractable,usages:[...record.usages],owner:record.owner??value});
  return cloned;
 };
}
function webSignatureInput(method,position,value){
 const prefix=`Failed to execute '${method}' on 'SubtleCrypto': ${position} argument is `;
 if(!isView(value)&&!(value instanceof ArrayBuffer)){
  throw invalid(prefix+'not instance of ArrayBuffer, Buffer, TypedArray, or DataView.');
 }
 const {view}=viewInfo(value);
 if(shared(view))throw invalid(prefix+'a view on a SharedArrayBuffer, which is not allowed.');
 return view;
}
function webSignature(method,a,k,v,s){
 if(!keys.has(k))throw invalid(`Failed to execute '${method}' on 'SubtleCrypto': 2nd argument is not of type CryptoKey.`);
 const signing=method==='sign';
 const signature=signing?undefined:webSignatureInput(method,'3rd',s);
 const data=webSignatureInput(method,signing?'3rd':'4th',v);
 const info=keyInfo(k);
 const params=asymmetric.webParams(a,info);
 if(info.algorithm.name.toUpperCase()!==params.algorithm)throw dom('InvalidAccessError','Key algorithm mismatch');
 if(!info.usages.includes(method))throw dom('InvalidAccessError','Unable to use this key to '+method);
 if(isKmac(params.algorithm)){
  const value=a.outputLength;
  if(value===undefined)throw TypeError("Failed to normalize algorithm: passed algorithm cannot be converted to 'KmacParams' because 'outputLength' is required in 'KmacParams'.");
  const bits=Math.trunc(+value);
  if(!Number.isFinite(bits)||bits<0||bits>0xffffffff)throw TypeError('Failed to normalize algorithm: outputLength in passed algorithm is outside the expected range of 0 to 4294967295.');
  if(bits%8)throw dom('NotSupportedError','Invalid KmacParams outputLength');
  const custom=a.customization;
  const customization=custom===undefined?undefined:webSignatureInput(method,'customization',custom);
  const op=params.algorithm.toLowerCase()+(signing?'':'.verify');
  return keyOp(info.id,method,op,[bits/8],data,undefined,signature,customization)
    .catch(()=>{throw dom('OperationError','The operation failed for an operation-specific reason')});
 }
 if(params.algorithm==='HMAC'){
  const op=signing?'hmac':'hmac.verify';
  return keyOp(info.id,method,op,[info.algorithm.hash.name],data,undefined,signature);
 }
 return signing?asymmetric.webSign(params,info,data):asymmetric.webVerify(params,info,signature,data);
}
const subtle={
 async getPublicKey(key,usages){return asymmetric.webPublic(keyInfo(key),usages)},
 async digest(a,v){return ab(await asyncOp('digest',[webHash(a)],bytes(v)))},
 async importKey(fmt,v,a,extractable,usages){if(asymmetric.isAsym(a))return asymmetric.webImport(fmt,v,a,extractable,usages);
  const argonName=argon.canonical(algo(a));
  if(isKmac(algo(a)?.toUpperCase())&&fmt==='raw')throw dom('NotSupportedError','Unable to import '+algo(a).toUpperCase()+' using raw format');
  if(argonName&&fmt!=='raw-secret')throw dom('NotSupportedError','Unable to import '+argonName+' using '+fmt+' format');
  if(algo(a)?.toUpperCase()==='AES-OCB'&&fmt==='raw')throw dom('NotSupportedError','Unable to import AES-OCB using raw format');
  if(fmt==='jwk'){
   const name=algo(a)?.toUpperCase();
   if(!['HMAC','KMAC128','KMAC256','AES-CBC','AES-GCM','AES-CTR','AES-OCB','CHACHA20-POLY1305'].includes(name))throw dom('NotSupportedError','Unsupported JWK algorithm');
   const hash=name==='HMAC'?{name:webHash(a.hash)}:undefined;
   v=readSecret(v,{name,hash},extractable,usages);
  }else if(fmt!=='raw'&&fmt!=='raw-secret')throw dom('NotSupportedError','Unsupported secret key format');
  return makeKey(bytes(v),a,extractable,usages)},
 async exportKey(fmt,k){const info=keyInfo(k);
  if(isKmac(info.algorithm.name)&&fmt==='raw')throw dom('NotSupportedError','Unable to export '+info.algorithm.name+' secret key using raw format');
  if(argon.canonical(info.algorithm.name))throw dom('NotSupportedError',info.algorithm.name+' key export is not supported');
  if(!info.extractable)throw dom('InvalidAccessError','key is not extractable');if(info.type&&info.type!=='secret')return asymmetric.webExport(fmt,info);if(fmt==='raw'&&info.algorithm.name==='AES-OCB')throw dom('NotSupportedError','Unable to export AES-OCB secret key using raw format');
  if(fmt==='raw'||fmt==='raw-secret')return ab(sync('key.export',[info.id]));
  if(fmt==='jwk')return writeSecret(buffer(sync('key.export',[info.id])),info.algorithm,info.usages);
  throw dom('NotSupportedError','Unsupported export format')},
 async sign(a,k,v){return ab(await webSignature('sign',a,k,v))},
 async verify(a,k,s,v){return webSignature('verify',a,k,v,s)},
 async deriveBits(p,k,n){const info=usable(k,p,'deriveBits'),name=info.algorithm.name;
  if(argon.canonical(name))return ab(await keyOp(info.id,'deriveBits',name.toLowerCase(),...argon.webParameters(p,n,bytes)));
  if(name==='ECDH'||name==='X25519'||name==='X448')return asymmetric.webDeriveBits(p.public,k,n,info);if(!['PBKDF2','HKDF'].includes(name)||n%8!==0)throw dom('NotSupportedError','Unsupported derivation');return ab(await keyOp(info.id,'deriveBits',name.toLowerCase(),name==='PBKDF2'?pbkdfArgs(p.iterations,integer(n/8,1,512),webHash(p.hash)):hkdfArgs(webHash(p.hash),n/8),undefined,bytes(p.salt),name==='HKDF'?bytes(p.info??new Uint8Array()):undefined))},
 async deriveKey(p,k,a,extractable,usages){const info=usable(k,p,'deriveKey'),name=info.algorithm.name;
  if(argon.canonical(name)){
   let bits=a.length;
   if(bits===undefined&&algo(a)?.toUpperCase()==='HMAC')bits=['SHA-384','SHA-512'].includes(webHash(a.hash))?1024:512;
   const params=argon.webParameters(p,bits,bytes);
   const target=keyDescription(bits/8,a,extractable,usages);
   const id=await keyOp(info.id,'deriveKey',name.toLowerCase(),...params,target.args);
   return adoptKey(id,target);
  }
  if(name==='ECDH'||name==='X25519'||name==='X448')return asymmetric.webDeriveKey(p.public,k,a,extractable,usages,info);if(!['PBKDF2','HKDF'].includes(name))throw dom('NotSupportedError','Unsupported derivation');const n=integer(a.length,8,4096);if(n%8!==0)throw dom('DataError','Invalid key length');const description=keyDescription(n/8,a,extractable,usages);const args=name==='PBKDF2'?pbkdfArgs(p.iterations,integer(n/8,1,512),webHash(p.hash)):hkdfArgs(webHash(p.hash),n/8);const id=await keyOp(info.id,'deriveKey',name.toLowerCase(),args,undefined,bytes(p.salt),name==='HKDF'?bytes(p.info??new Uint8Array()):undefined,undefined,description.args);return adoptKey(id,description)},
 encrypt(a,k,v){try{return cipher('encrypt',a,k,v)}catch(e){return Promise.reject(e)}},
 decrypt(a,k,v){try{return cipher('decrypt',a,k,v)}catch(e){return Promise.reject(e)}},
 async generateKey(a,extractable,usages){
  if(asymmetric.isAsym(a))return asymmetric.webGenerate(a,extractable,usages);
  const name=algo(a)?.toUpperCase();
  if(isKmac(name)){
   const length=typeof a==='object'?a.length:undefined;
   const bits=kmacBits(length===undefined?(name==='KMAC128'?128:256):length);
   return makeKey(undefined,{name,length:bits},extractable,usages,bits/8);
  }
  const n=name==='CHACHA20-POLY1305'?256:a.length??(name==='HMAC'?(['SHA-384','SHA-512'].includes(webHash(a.hash))?1024:512):0);integer(n,8,4096);if(n%8!==0)throw dom('DataError','Invalid key length');return makeKey(undefined,a,extractable,usages,n/8)}
};
function cipher(op,a,k,v){
 const info=usable(k,a,op),name=info.algorithm.name;
 if(name==='RSA-OAEP'){
  if(info.type==='secret')throw dom('InvalidAccessError','RSA key required');
  const hash=info.algorithm.hash?.name.toLowerCase().replace('-','');
  if(!hash)throw dom('OperationError','RSA-OAEP hash missing');
  const label=a.label===undefined?undefined:buffer(bytes(a.label)).toString('base64');
  try{return keyOp(info.id,op,op==='encrypt'?'asym.encrypt':'asym.decrypt',{padding:'oaep',hash,label},bytes(v)).then(r=>ab(r),e=>{throw dom('OperationError',e.message)})}
  catch(e){throw dom('OperationError',e.message)}
 }
 const chacha=name==='ChaCha20-Poly1305';
 if(!chacha&&!['AES-GCM','AES-CBC','AES-CTR','AES-OCB'].includes(name))throw dom('NotSupportedError','Unsupported cipher algorithm');
 if(chacha&&a.tagLength!==undefined&&a.tagLength!==128)throw dom('OperationError',a.tagLength+' is not a valid ChaCha20-Poly1305 tag length');
 const tagLength=a.tagLength===undefined?128:a.tagLength;
 const aesAead=name==='AES-GCM'||name==='AES-OCB';
 if(name==='AES-OCB'&&![96,128].includes(tagLength))throw dom('OperationError',tagLength+' is not a valid AES-OCB tag length');
 if(name==='AES-GCM'&&![96,104,112,120,128].includes(tagLength))throw dom('OperationError',tagLength+' is not a valid AES-GCM tag length');
 if(name==='AES-CBC'&&bytes(a.iv).length!==16)throw dom('OperationError','algorithm.iv must contain exactly 16 bytes');
 if(name==='AES-CTR'){
  if(!Number.isInteger(a.length)||a.length<1||a.length>128)throw dom('OperationError','Invalid CTR counter length');
  if(![32,64,128].includes(a.length))throw dom('NotSupportedError','Only 32, 64 and 128-bit CTR counters supported');
 }
 try{return keyOp(info.id,op,name.toLowerCase()+'.'+op,aesAead?[tagLength/8]:name==='AES-CTR'?[a.length]:[],bytes(v),undefined,bytes(name==='AES-CTR'?a.counter:a.iv),(chacha||aesAead)&&a.additionalData!==undefined?bytes(a.additionalData):undefined).then(ab,e=>{throw dom('OperationError',e.message)})}
 catch(e){throw dom('OperationError',e.message)}
}
const webcrypto={subtle,CryptoKey,getRandomValues(v){
 const name=isView(v)?typedName(v):undefined;
 if(name===undefined||name==='Float16Array'||name==='Float32Array'||name==='Float64Array')throw dom('TypeMismatchError','The data argument must be an integer-type TypedArray');
 if(typedLength(v)>65536)throw dom('QuotaExceededError','The requested length exceeds 65,536 bytes');
 return randomFillSync(v)
},randomUUID};
const ciphers=require("./crypto-cipher.cjs")({sync,bytes,buffer,invalid,error,secretInfo:k=>secrets.get(k)});
const {macFactory,getMacs}=require("./crypto-mac.ts");
const createMac=macFactory({sync,bytes,secret:key=>secrets.get(key),digest:normalized});
const primes=require("./crypto-primes.ts").primeProvider({bytes,ab,sync,asyncOp});
module.exports={...primes,createMac,getMacs,Certificate,secureHeapUsed,...asymmetric.node,...ciphers,createHash:(a,o)=>new Hash(a,o),createHmac:(a,k,o)=>new Hmac(a,k,o),createSecretKey,KeyObject,CryptoKey,randomBytes,randomFill,randomFillSync,randomInt,randomUUID,randomUUIDv7,argon2,argon2Sync,webcrypto,subtle,getRandomValues:webcrypto.getRandomValues,pbkdf2Sync,pbkdf2,hkdfSync,hkdf,scryptSync,scrypt,timingSafeEqual,getHashes:()=>[...names]};

// These Node convenience APIs reuse the same bounded native providers.
function hash(algorithm, data, output = "hex") {
  const encoding = typeof output === "object" ? output.outputEncoding ?? "hex" : output;
  return new Hash(algorithm,typeof output==="object"?output:undefined).update(data).digest(encoding === "buffer" ? undefined : encoding);
}
function keySize(type, options) {
  if (type === "aes" && [128, 192, 256].includes(options?.length)) return options.length / 8;
  if (type === "hmac") return Math.floor(integer(options?.length, 8, 8 * 1024 * 1024 * 8) / 8);
  throw error("ERR_INVALID_ARG_VALUE", "Expected AES (128/192/256) or HMAC key length");
}
function generatedKey(raw) {
  try { return createSecretKey(raw); }
  finally { raw.fill(0); }
}
function generateKeySync(type, options) {
  return generatedKey(randomBytes(keySize(type, options)));
}
function generateKey(type, options, callback) {
  if (typeof callback !== "function") throw invalid("Expected callback");
  randomBytes(keySize(type, options), (failure, raw) => {
    if (failure) return callback(failure);
    let key;
    try { key = generatedKey(raw); }
    catch (cause) { callback(cause); return; }
    callback(null, key);
  });
}
function deprecatedConstructor(ctor,code){
 let warned=false;
 function notify(){
  if(warned)return;
  warned=true;
  process.emitWarning('crypto.'+(ctor===Hash?'Hash':'Hmac')+' constructor is deprecated.','DeprecationWarning',code);
 }
 return new Proxy(ctor,{
  apply(target,receiver,args){notify();return Reflect.construct(target,args)},
  construct(target,args,newTarget){notify();return Reflect.construct(target,args,newTarget)}
 });
}
Object.assign(module.exports, {
  hash, generateKey, generateKeySync, Hash: deprecatedConstructor(Hash,'DEP0179'), Hmac: deprecatedConstructor(Hmac,'DEP0181'),
  X509Certificate: require("./x509.ts").certificateClass(module.exports),
});

require("./crypto-provider.ts").installProviderControls(module.exports,
  typeof __CAVETTO_CHILD__!=="undefined" && __CAVETTO_CHILD__);
module.exports.parsePKCS12=require("./crypto-pkcs12.ts").pkcs12Provider({
  bytes,sync,adopt:asymmetric.adoptNodeKey,Certificate:module.exports.X509Certificate
});

Object.assign(module.exports,require("./crypto-dh.ts").dhProvider({sync,bytes,keyClean}));
let warnedPseudo=false;
for(const alias of ['pseudoRandomBytes','prng','rng']){
 Object.defineProperty(module.exports,alias,{configurable:true,writable:true,value:function(size,cb){
   if(!warnedPseudo&&process.execArgv?.includes('--pending-deprecation')){
     warnedPseudo=true;
     process.emitWarning('crypto.pseudoRandomBytes is deprecated.','DeprecationWarning','DEP0115');
   }
   return randomBytes(size,cb);
 }});
}
