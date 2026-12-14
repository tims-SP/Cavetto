// Node semantics in JS; cryptographic primitives and bounded jobs in Rust.
const {Buffer}=require('buffer'),{Transform}=require('stream'),{cryptoSync:sync,cryptoAsync:asyncOp,cryptoKeyAsync:keyOp}=require('./bridge.cjs');
const error=(code,message)=>Object.assign(new Error(message),{code});
const invalid=message=>error('ERR_INVALID_ARG_TYPE',message);
// Use intrinsic view metadata, not shadowable public properties. The host
// still rejects shared and detached backing buffers at the native boundary.
const typedProto=Object.getPrototypeOf(Uint8Array.prototype),intrinsic=(p,k)=>Function.call.bind(Object.getOwnPropertyDescriptor(p,k).get);
const typedBuffer=intrinsic(typedProto,'buffer'),typedOffset=intrinsic(typedProto,'byteOffset'),typedLength=intrinsic(typedProto,'byteLength'),typedName=intrinsic(typedProto,Symbol.toStringTag);
const dataBuffer=intrinsic(DataView.prototype,'buffer'),dataOffset=intrinsic(DataView.prototype,'byteOffset'),dataLength=intrinsic(DataView.prototype,'byteLength');
const abLength=intrinsic(ArrayBuffer.prototype,'byteLength'),isView=ArrayBuffer.isView,ByteView=Uint8Array;
const widths={Int8Array:1,Uint8Array:1,Uint8ClampedArray:1,Int16Array:2,Uint16Array:2,Float16Array:2,Int32Array:4,Uint32Array:4,Float32Array:4,Float64Array:8,BigInt64Array:8,BigUint64Array:8};
function viewInfo(v){
 if(isView(v)){const name=typedName(v);if(name!==undefined)return {view:new ByteView(typedBuffer(v),typedOffset(v),typedLength(v)),unit:widths[name]};return {view:new ByteView(dataBuffer(v),dataOffset(v),dataLength(v)),unit:1}}
 try{return {view:new ByteView(v,0,abLength(v)),unit:1}}catch{throw invalid('Expected ArrayBuffer or byte view')}
}
const bytes=(v,enc)=>typeof v==='string'?Buffer.from(v,enc):viewInfo(v).view;
const buffer=v=>Buffer.from(v.buffer,v.byteOffset,v.byteLength);
const ab=v=>v.byteOffset===0&&v.byteLength===v.buffer.byteLength?v.buffer:v.buffer.slice(v.byteOffset,v.byteOffset+v.byteLength);
const algo=a=>typeof a==='string'?a:a?.name;
const integer=(n,min,max)=>{if(!Number.isSafeInteger(n)||n<min||n>max)throw error('ERR_OUT_OF_RANGE','Invalid size or integer');return n};
const names=['sha1','sha224','sha256','sha384','sha512','md5'];
const normalized=a=>{const n=algo(a)?.toLowerCase().replaceAll('-','');if(!names.includes(n))throw error('ERR_CRYPTO_INVALID_DIGEST','Unsupported digest');return n};
const clean=typeof FinalizationRegistry==='function'?new FinalizationRegistry(id=>{try{sync('hash.drop',[id])}catch{}}):null;
const secrets=new WeakMap();
class KeyObject{
 constructor(){if(new.target===KeyObject)throw invalid('Use createSecretKey')}
 get type(){return 'secret'}
 get [Symbol.toStringTag](){return 'KeyObject'}
 get symmetricKeySize(){return secret(this).length}
 export(options){if(options?.format==='jwk')return {kty:'oct',k:buffer(secret(this)).toString('base64').replaceAll('+','-').replaceAll('/','_').replace(/=+$/,'')};return Buffer.from(secret(this))}
 equals(other){return other instanceof KeyObject&&this.symmetricKeySize===other.symmetricKeySize&&timingSafeEqual(secret(this),secret(other))}
}
class SecretKey extends KeyObject{constructor(raw){super();secrets.set(this,Uint8Array.from(raw))}}
function secret(key){const v=secrets.get(key);if(!v)throw invalid('Invalid secret key');return v}
function createSecretKey(key,encoding){return new SecretKey(bytes(key,encoding))}
class Hash extends Transform{
 #id;#hmac;
 constructor(kind,key,opts,id){super(opts);this.#hmac=key!==undefined;this.#id=id??sync(this.#hmac?'hmac.new':'hash.new',[normalized(kind)],this.#hmac?(key instanceof KeyObject?secret(key):bytes(key,opts?.encoding)):undefined);clean?.register(this,this.#id,this)}
 update(v,enc){if(!this.#id)throw error('ERR_CRYPTO_HASH_FINALIZED','Digest already called');sync('hash.update',[this.#id],bytes(v,enc));return this}
 digest(enc){if(!this.#id)throw error('ERR_CRYPTO_HASH_FINALIZED','Digest already called');const b=buffer(sync('hash.digest',[this.#id]));this.#id=0;clean?.unregister(this);return enc?b.toString(enc):b}
 copy(){if(this.#hmac)throw error('ENOTSUP','HMAC copy unsupported');if(!this.#id)throw error('ERR_CRYPTO_HASH_FINALIZED','Digest already called');return new Hash('sha256',undefined,undefined,sync('hash.copy',[this.#id]))}
 _transform(v,enc,cb){try{this.update(v,enc);cb()}catch(e){cb(e)}}
 _flush(cb){try{this.push(this.digest());cb()}catch(e){cb(e)}}
 _destroy(e,cb){if(this.#id){sync('hash.drop',[this.#id]);this.#id=0;clean?.unregister(this)}cb(e)}
}
function randomBytes(n,cb){integer(n,0,8*1024*1024);if(cb!==undefined){if(typeof cb!=='function')throw invalid('callback');asyncOp('random',[n]).then(v=>cb(null,buffer(v)),cb);return}return buffer(sync('random',[n]))}
function randomFillSync(v,offset=0,size){const {view,unit}=viewInfo(v);integer(offset,0,view.length/unit);size=size===undefined?view.length/unit-offset:integer(size,0,view.length/unit-offset);sync('random.fill',[],view.subarray(offset*unit,(offset+size)*unit));return v}
function randomFill(v,offset,size,cb){if(typeof offset==='function'){cb=offset;offset=0;size=undefined}else if(typeof size==='function'){cb=size;size=undefined}if(typeof cb!=='function')throw invalid('callback');const {view,unit}=viewInfo(v);integer(offset,0,view.length/unit);size=size===undefined?view.length/unit-offset:integer(size,0,view.length/unit-offset);asyncOp('random',[size*unit]).then(b=>{try{view.set(b,offset*unit)}catch(e){cb(e);return}cb(null,v)},cb)}
function randomUUID(options){if(options!==undefined&&(options===null||typeof options!=='object'||options.disableEntropyCache!==undefined&&typeof options.disableEntropyCache!=='boolean'))throw invalid('randomUUID options');const b=randomBytes(16);b[6]=(b[6]&15)|64;b[8]=(b[8]&63)|128;const s=b.toString('hex');return [s.slice(0,8),s.slice(8,12),s.slice(12,16),s.slice(16,20),s.slice(20)].join('-')}
function randomInt(min,max,cb){if(typeof max==='function'){cb=max;max=min;min=0}else if(max===undefined){max=min;min=0}integer(min,Number.MIN_SAFE_INTEGER,Number.MAX_SAFE_INTEGER);integer(max,min+1,Number.MAX_SAFE_INTEGER);const range=integer(max-min,1,2**48-1),lim=2**48-(2**48%range);const draw=()=>{let n;do{n=randomBytes(6).readUIntBE(0,6)}while(n>=lim);return min+n%range};if(cb!==undefined){if(typeof cb!=='function')throw invalid('callback');queueMicrotask(()=>cb(null,draw()));return}return draw()}
function timingSafeEqual(a,b){if(!ArrayBuffer.isView(a)&&!(a instanceof ArrayBuffer)||!ArrayBuffer.isView(b)&&!(b instanceof ArrayBuffer))throw invalid('buffer required');return sync('equal',[],bytes(a),bytes(b))}
function pbkdfArgs(i,n,a){return [normalized(a),integer(i,1,1000000),integer(n,1,512)]}
function pbkdf2Sync(k,s,i,n,a){return buffer(sync('pbkdf2',pbkdfArgs(i,n,a),bytes(k),bytes(s)))}
function pbkdf2(k,s,i,n,a,cb){if(typeof cb!=='function')throw invalid('callback');asyncOp('pbkdf2',pbkdfArgs(i,n,a),bytes(k),bytes(s)).then(v=>cb(null,buffer(v)),cb)}
function hkdfArgs(d,n){const name=normalized(d),len={sha1:20,sha256:32,sha384:48,sha512:64}[name];if(!len)throw error('ERR_CRYPTO_INVALID_DIGEST','Unsupported HKDF digest');return [name,integer(n,0,len*255)]}
function hkdfSync(d,k,s,i,n){return ab(sync('hkdf',hkdfArgs(d,n),k instanceof KeyObject?secret(k):bytes(k),bytes(s),bytes(i)))}
function hkdf(d,k,s,i,n,cb){if(typeof cb!=='function')throw invalid('callback');asyncOp('hkdf',hkdfArgs(d,n),k instanceof KeyObject?secret(k):bytes(k),bytes(s),bytes(i)).then(v=>cb(null,ab(v)),cb)}
const keys=new WeakMap(),token={};
const keyClean=typeof FinalizationRegistry==='function'?new FinalizationRegistry(id=>{try{sync('key.drop',[id])}catch{}}):null;
class CryptoKey{
 constructor(t){if(t!==token)throw new TypeError('Illegal constructor')}
 get type(){return keyInfo(this).type??'secret'}
 get [Symbol.toStringTag](){return 'CryptoKey'}
 get algorithm(){return structuredAlgorithm(keyInfo(this).algorithm)}
 get extractable(){return keyInfo(this).extractable}
 get usages(){return [...keyInfo(this).usages]}
}
function structuredAlgorithm(a){return {...a,...(a.hash?{hash:{...a.hash}}:{}),...(a.publicExponent?{publicExponent:Uint8Array.from(a.publicExponent)}:{})}}
function keyInfo(k){const info=keys.get(k);if(!info)throw invalid('Expected CryptoKey');return info}
function dom(name,message){return typeof DOMException==='function'?new DOMException(message,name):Object.assign(Error(message),{name})}
function webHash(a){const h=normalized(a);if(!['sha1','sha256','sha384','sha512'].includes(h))throw dom('NotSupportedError','Unsupported WebCrypto digest');return 'SHA-'+h.slice(3)}
function keyDescription(length,alg,extractable,usages){
 if(!Array.isArray(usages)||usages.length===0)throw dom('SyntaxError','Key usages must not be empty');
 const name=algo(alg)?.toUpperCase();let canonical,allowed;
 if(name==='HMAC'){const hash=webHash(alg.hash);if(!length||alg.length!==undefined&&alg.length!==length*8)throw dom('DataError','Unsupported HMAC key length');canonical={name,hash:{name:hash},length:length*8};allowed=['sign','verify']}
 else if(name==='PBKDF2'){if(extractable)throw dom('SyntaxError','PBKDF2 keys cannot be extracted');canonical={name};allowed=['deriveBits','deriveKey']}
 else if(name==='AES-GCM'){if(![16,32].includes(length))throw dom('DataError','Only 128 and 256 bit AES-GCM supported');canonical={name,length:length*8};allowed=['encrypt','decrypt']}
 else throw dom('NotSupportedError','Unsupported key algorithm');
 if(usages.some(x=>!allowed.includes(x)))throw dom('SyntaxError','Invalid key usage');
 const u=[...new Set(usages)];return {algorithm:canonical,extractable:!!extractable,usages:u,args:[name,!!extractable,u,length]};
}
function adoptKey(id,description){const k=new CryptoKey(token);keys.set(k,{id,type:description.type,algorithm:description.algorithm,extractable:description.extractable,usages:description.usages});keyClean?.register(k,id,k);return k}
function makeKey(raw,alg,extractable,usages,generatedLength){
 const description=keyDescription(generatedLength??raw.length,alg,extractable,usages);
 const id=generatedLength===undefined?sync('key.import',description.args,raw):sync('key.generate',description.args);
 return adoptKey(id,description);
}

function usable(k,a,usage){const info=keyInfo(k);if(info.algorithm.name.toUpperCase()!==algo(a)?.toUpperCase()||!info.usages.includes(usage))throw dom('InvalidAccessError','Key algorithm or usage mismatch');return info}
const asymmetric=require("./crypto-asymmetric.cjs")({KeyObject,bytes,buffer,ab,sync,asyncOp,keyOp,error,invalid,dom,keyClean,adoptKey,webHash});
const subtle={
 async digest(a,v){return ab(await asyncOp('digest',[webHash(a)],bytes(v)))},
 async importKey(fmt,v,a,extractable,usages){if(asymmetric.isAsym(a))return asymmetric.webImport(fmt,v,a,extractable,usages);if(fmt!=='raw')throw dom('NotSupportedError','Only raw secret keys supported');return makeKey(bytes(v),a,extractable,usages)},
 async exportKey(fmt,k){const info=keyInfo(k);if(!info.extractable)throw dom('InvalidAccessError','Key is not extractable');if(info.type&&info.type!=='secret')return asymmetric.webExport(fmt,info);if(fmt==='raw')return ab(sync('key.export',[info.id]));throw dom('NotSupportedError','Only raw export supported')},
 async sign(a,k,v){const info=usable(k,a,'sign');if(info.type&&info.type!=='secret')return asymmetric.webSign(a,info,v);if(info.algorithm.name!=='HMAC')throw dom('NotSupportedError','Only HMAC signing supported');return ab(await keyOp(info.id,'sign','hmac',[info.algorithm.hash.name],bytes(v)))},
 async verify(a,k,s,v){const info=usable(k,a,'verify');if(info.type&&info.type!=='secret')return asymmetric.webVerify(a,info,s,v);if(info.algorithm.name!=='HMAC')throw dom('NotSupportedError','Only HMAC verification supported');const sign=await keyOp(info.id,'verify','hmac',[info.algorithm.hash.name],bytes(v)),sig=bytes(s);return sign.length===sig.length&&timingSafeEqual(sign,sig)},
 async deriveBits(p,k,n){const info=usable(k,p,'deriveBits');if(info.algorithm.name!=='PBKDF2'||n%8!==0)throw dom('NotSupportedError','Unsupported derivation');return ab(await keyOp(info.id,'deriveBits','pbkdf2',pbkdfArgs(p.iterations,n/8,webHash(p.hash)),undefined,bytes(p.salt)))},
 async deriveKey(p,k,a,extractable,usages){const info=usable(k,p,'deriveKey');if(info.algorithm.name!=='PBKDF2')throw dom('NotSupportedError','Unsupported derivation');const n=integer(a.length,8,4096);if(n%8!==0)throw dom('DataError','Invalid key length');const description=keyDescription(n/8,a,extractable,usages);const id=await keyOp(info.id,'deriveKey','pbkdf2',pbkdfArgs(p.iterations,n/8,webHash(p.hash)),undefined,bytes(p.salt),undefined,undefined,description.args);return adoptKey(id,description)},
 async encrypt(a,k,v){return cipher('encrypt',a,k,v)},
 async decrypt(a,k,v){return cipher('decrypt',a,k,v)},
 async generateKey(a,extractable,usages){if(asymmetric.isAsym(a))return asymmetric.webGenerate(a,extractable,usages);const name=algo(a)?.toUpperCase(),n=a.length??(name==='HMAC'?(['SHA-384','SHA-512'].includes(webHash(a.hash))?1024:512):0);integer(n,8,4096);if(n%8!==0)throw dom('DataError','Invalid key length');return makeKey(undefined,a,extractable,usages,n/8)}
};
async function cipher(op,a,k,v){const info=usable(k,a,op);if(info.algorithm.name!=='AES-GCM'||a.tagLength!==undefined&&a.tagLength!==128)throw dom('NotSupportedError','Only AES-GCM with 128-bit tag supported');try{return ab(await keyOp(info.id,op,'aes-gcm.'+op,[],bytes(v),undefined,bytes(a.iv),a.additionalData===undefined?undefined:bytes(a.additionalData)))}catch(e){throw dom('OperationError',e.message)}}
const webcrypto={subtle,CryptoKey,getRandomValues(v){if(!ArrayBuffer.isView(v)||v instanceof DataView||v instanceof Float32Array||v instanceof Float64Array||v.byteLength>65536)throw dom('QuotaExceededError','Integer TypedArray up to 65536 bytes required');return randomFillSync(v)},randomUUID};
module.exports={...asymmetric.node,createHash:(a,o)=>new Hash(a,undefined,o),createHmac:(a,k,o)=>new Hash(a,k,o),createSecretKey,KeyObject,CryptoKey,randomBytes,randomFill,randomFillSync,randomInt,randomUUID,webcrypto,subtle,getRandomValues:webcrypto.getRandomValues,pbkdf2Sync,pbkdf2,hkdfSync,hkdf,timingSafeEqual,getHashes:()=>[...names],getFips:()=>0};
