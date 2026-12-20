// Node stream/API semantics only. Native cipher states own provider keys.
const {Transform}=require('stream'),{Buffer}=require('buffer'),{StringDecoder}=require('string_decoder');
const {callable, validateOptions} = require("./crypto-options.ts");
module.exports=function createAdapters({sync,bytes,buffer,invalid,error,secretInfo}){
 const {cipherNames: names, getCipherInfo} = require("./cipher-info.ts");
 const clean=typeof FinalizationRegistry==='function'?new FinalizationRegistry(id=>{try{sync('cipher.drop',[id])}catch{}}):null;

 let warnedShortTag=false;
 class CipherBase extends Transform{
  #id;#encrypt;#aead;#tag;#tagLength;#gcm;#ivLength;#xts;#updated=false;#decoder;#encoding;
  constructor(name,key,iv,options,enc){
   super(options);if(typeof name!=='string')throw invalid('The "cipher" argument must be of type string. Received '+require('util').inspect(name));name=name.toLowerCase().replace(/^aes(128|192|256)$/, "aes-$1-cbc");
   if(!names.includes(name))throw error('ERR_CRYPTO_UNKNOWN_CIPHER','Unknown cipher');
   this.#encrypt=enc;this.#aead=name.endsWith('-gcm')||name==='chacha20-poly1305';
   this.#xts=name.endsWith('-xts');
   this.#gcm=name.endsWith('-gcm');
   this.#tagLength=validateOptions(options, this.#aead, this.#gcm);
   if(iv===undefined)throw invalid('Initialization vector required');
   const nonce=iv===null?new Uint8Array():bytes(iv);
   const expected=getCipherInfo(name);
   if((this.#gcm&&nonce.length===0)||(!this.#gcm&&nonce.length!==(expected.ivLength??0))){
    throw error('ERR_CRYPTO_INVALID_IV','Invalid initialization vector');
   }
   this.#ivLength=nonce.length;
   if(this.#gcm&&this.#tagLength<16&&![12,16].includes(this.#ivLength))throw error('ERR_CRYPTO_INVALID_IV','Short GCM tags require a 12 or 16 byte IV');
   const info=secretInfo(key);
   const input=info?undefined:bytes(key);
   if((info?.length??input.length)!==expected.keyLength)throw error('ERR_CRYPTO_INVALID_KEYLEN','Invalid key length');
   this.#id=sync('cipher.new',{name,encrypt:enc,key:info?.id},input,nonce);
   clean?.register(this,this.#id,this);
  }
  #call(op,args=[],data){if(this.#id===undefined)throw error('ERR_CRYPTO_INVALID_STATE','Cipher finalized');try{return sync(op,[this.#id,...args],data)}catch(e){try{sync('cipher.drop',[this.#id])}finally{this.#id=undefined;clean?.unregister(this)}throw e}}
  #output(raw,enc,final=false){
   const b=buffer(raw);
   if(!enc||enc==='buffer'){if(this.#decoder)throw invalid('Output encoding cannot change');return b}
   if(!this.#decoder){this.#encoding=enc;this.#decoder=new StringDecoder(enc)}
   else if(enc!==this.#encoding)throw invalid('Output encoding cannot change');
   return final?this.#decoder.end(b):this.#decoder.write(b);
  }
  update(value,inputEncoding,outputEncoding){
   const data=bytes(value,inputEncoding);
   if(this.#xts&&(this.#updated||data.length<16))throw error('ERR_CRYPTO_INVALID_STATE','Trying to add data in unsupported state');
   const result=this.#call('cipher.update',[],data);
   this.#updated=true;
   return this.#output(result,outputEncoding);
  }
  final(outputEncoding){
   let raw;
   try { raw=this.#call('cipher.final',[this.#tagLength??16]); }
   catch(e){
     if(e.code==='ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH'&&this.#encrypt){
       e.code='ERR_OSSL_DATA_NOT_MULTIPLE_OF_BLOCK_LENGTH';
       e.reason=e.message='data not multiple of block length';
     }else if(e.code==='ERR_OSSL_BAD_DECRYPT')e.reason=e.message='bad decrypt';
     else if(e.code==='ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH'){
       e.library='Provider routines';
       e.reason=e.message='wrong final block length';
     }
     throw e;
   }
   this.#id=undefined;clean?.unregister(this);
   if(this.#aead&&this.#encrypt){const size=this.#tagLength??16;if(raw.length<size)throw error('ERR_CRYPTO_INVALID_STATE','Missing tag');this.#tag=buffer(raw.subarray(raw.length-size));return this.#output(raw.subarray(0,raw.length-size),outputEncoding,true)}
   return this.#output(raw,outputEncoding,true)
  }
  setAutoPadding(v=true){if(typeof v!=='boolean')throw invalid('Expected boolean padding');this.#call('cipher.padding',[v]);return this}
  setAAD(v){if(!this.#aead)throw error('ERR_CRYPTO_INVALID_STATE','Not an AEAD cipher');this.#call('cipher.aad',[],bytes(v));return this}
  setAuthTag(v){if(!this.#aead||this.#encrypt)throw error('ERR_CRYPTO_INVALID_STATE','Not an AEAD decipher');const tag=bytes(v);
   if(tag.length!==(this.#tagLength??tag.length)||tag.length>16||tag.length<(this.#gcm?12:16)){
    throw Object.assign(new TypeError('Invalid authentication tag length: '+tag.length),{code:'ERR_CRYPTO_INVALID_AUTH_TAG'});
   }
   if(tag.length<16&&this.#tagLength===undefined){
    if(![12,16].includes(this.#ivLength))throw error('ERR_CRYPTO_INVALID_IV','Short GCM tags require a 12 or 16 byte IV');
    if(!warnedShortTag){
     warnedShortTag=true;
     process.emitWarning('Using AES-GCM authentication tags of less than 128 bits without specifying the authTagLength option when initializing decryption is deprecated.','DeprecationWarning','DEP0182');
    }
   }
   this.#call('cipher.tag',[],tag);this.#tagLength=tag.length;return this
  }
  getAuthTag(){if(!this.#tag)throw error('ERR_CRYPTO_INVALID_STATE','Authentication tag unavailable');return Buffer.from(this.#tag)}
  _transform(v,enc,cb){try{cb(null,this.update(v,enc))}catch(e){cb(e)}}
  _flush(cb){try{cb(null,this.final())}catch(e){cb(e)}}
  _destroy(e,cb){try{if(this.#id!==undefined){sync('cipher.drop',[this.#id]);this.#id=undefined;clean?.unregister(this)}}catch(err){e=e||err}cb(e)}
 }
 class Cipheriv extends CipherBase{constructor(name,key,iv,opts){super(name,key,iv,opts,true)}}
 class Decipheriv extends CipherBase{constructor(name,key,iv,opts){super(name,key,iv,opts,false)}}
 return {Cipheriv:callable(Cipheriv),Decipheriv:callable(Decipheriv),createCipheriv:(...a)=>new Cipheriv(...a),createDecipheriv:(...a)=>new Decipheriv(...a),getCiphers:()=>[...names,'aes128','aes192','aes256'],getCipherInfo};
}
