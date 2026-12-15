// Node stream/API semantics only. Native cipher states own provider keys.
const {Transform}=require('stream'),{Buffer}=require('buffer'),{StringDecoder}=require('string_decoder');
module.exports=function createAdapters({sync,bytes,buffer,invalid,error,secretInfo}){
 const names=['aes-128-cbc','aes-192-cbc','aes-256-cbc','aes-128-ctr','aes-192-ctr','aes-256-ctr','aes-128-gcm','aes-256-gcm','chacha20-poly1305'];
 const clean=typeof FinalizationRegistry==='function'?new FinalizationRegistry(id=>{try{sync('cipher.drop',[id])}catch{}}):null;
 class CipherBase extends Transform{
  #id;#encrypt;#aead;#tag;#decoder;#encoding;
  constructor(name,key,iv,options,enc){
   super(options);if(typeof name!=='string')throw invalid('Cipher algorithm');name=name.toLowerCase();
   if(!names.includes(name))throw error('ENOTSUP','Unsupported cipher algorithm');
   this.#encrypt=enc;this.#aead=name.endsWith('-gcm')||name==='chacha20-poly1305';
   if(options?.authTagLength!==undefined&&(!this.#aead||options.authTagLength!==16))throw error('ERR_CRYPTO_INVALID_AUTH_TAG','Only 16-byte AEAD tags supported');
   const info=secretInfo(key);
   this.#id=sync('cipher.new',{name,encrypt:enc,key:info?.id},info?undefined:bytes(key),bytes(iv));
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
  update(value,inputEncoding,outputEncoding){return this.#output(this.#call('cipher.update',[],bytes(value,inputEncoding)),outputEncoding)}
  final(outputEncoding){
   const raw=this.#call('cipher.final');this.#id=undefined;clean?.unregister(this);
   if(this.#aead&&this.#encrypt){if(raw.length<16)throw error('ERR_CRYPTO_INVALID_STATE','Missing tag');this.#tag=buffer(raw.subarray(raw.length-16));return this.#output(raw.subarray(0,raw.length-16),outputEncoding,true)}
   return this.#output(raw,outputEncoding,true)
  }
  setAutoPadding(v=true){if(typeof v!=='boolean')throw invalid('Expected boolean padding');this.#call('cipher.padding',[v]);return this}
  setAAD(v){if(!this.#aead)throw error('ERR_CRYPTO_INVALID_STATE','Not an AEAD cipher');this.#call('cipher.aad',[],bytes(v));return this}
  setAuthTag(v){if(!this.#aead||this.#encrypt)throw error('ERR_CRYPTO_INVALID_STATE','Not an AEAD decipher');this.#call('cipher.tag',[],bytes(v));return this}
  getAuthTag(){if(!this.#tag)throw error('ERR_CRYPTO_INVALID_STATE','Authentication tag unavailable');return Buffer.from(this.#tag)}
  _transform(v,enc,cb){try{cb(null,this.update(v,enc))}catch(e){cb(e)}}
  _flush(cb){try{cb(null,this.final())}catch(e){cb(e)}}
  _destroy(e,cb){try{if(this.#id!==undefined){sync('cipher.drop',[this.#id]);this.#id=undefined;clean?.unregister(this)}}catch(err){e=e||err}cb(e)}
 }
 class Cipheriv extends CipherBase{constructor(name,key,iv,opts){super(name,key,iv,opts,true)}}
 class Decipheriv extends CipherBase{constructor(name,key,iv,opts){super(name,key,iv,opts,false)}}
 return {Cipheriv,Decipheriv,createCipheriv:(...a)=>new Cipheriv(...a),createDecipheriv:(...a)=>new Decipheriv(...a),getCiphers:()=>[...names]};
}
