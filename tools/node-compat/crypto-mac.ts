// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {Transform,type TransformCallback,type TransformOptions} from "node:stream";
import {received} from "./argument-errors.ts";

const names=["blake2bmac","blake2smac","cmac","gmac","hmac","kmac-128","kmac-256","kmac128","kmac256","poly1305","siphash"];
export function getMacs(){return names.slice()}

type Bridge={
  sync:(op:string,args:unknown,a?:Uint8Array,b?:Uint8Array,c?:Uint8Array)=>unknown;
  bytes:(data:unknown,encoding?:string)=>Uint8Array;
  secret:(key:unknown)=>{id:number,length:number}|undefined;
  digest:(name:string)=>string;
};
type Handle={id:number,gmac:boolean};
const optionsByName:Record<string,string[]>={
  hmac:["digest"],cmac:["cipher"],gmac:["cipher","iv"],poly1305:[],
  kmac128:["customization","outputLength"],kmac256:["customization","outputLength"],
  blake2bmac:["customization","salt","outputLength"],blake2smac:["customization","salt","outputLength"],
  siphash:["outputLength"],
};
function badType(name:string,value:unknown):never{
  throw Object.assign(new TypeError('Invalid type for "'+name+'". Received '+received(value)),{code:"ERR_INVALID_ARG_TYPE"});
}
function badValue(name:string):never{
  throw Object.assign(new TypeError('Invalid value for "'+name+'"'),{code:"ERR_INVALID_ARG_VALUE"});
}
function failure(code:string,message:string):never{
  throw Object.assign(new Error(message),{code});
}
function unsupported():never{
  throw Object.assign(new Error("error:0308010C:digital envelope routines::unsupported"),{
    code:"ERR_OSSL_EVP_UNSUPPORTED",library:"digital envelope routines",reason:"unsupported",
  });
}
function nameOf(key:string,value:unknown){
  if(typeof value!=="string")badType(key,value);
  if(!value||value.includes("\0"))badValue(key);
  return value.toLowerCase();
}
function encoding(value:unknown,output:boolean):BufferEncoding|undefined{
  if(value===undefined)return;
  const name=output?"outputEncoding":"inputEncoding";
  if(typeof value!=="string")badType(name,value);
  if(output&&value.toLowerCase()==="buffer")return;
  if(value==="")return "utf8";
  if(!Buffer.isEncoding(value))badValue(name);
  return value.toLowerCase() as BufferEncoding;
}
function nativeHandle(api:Bridge,algorithm:unknown,key:unknown,options:unknown):Handle{
  const name=nameOf("algorithm",algorithm);
  if(options!==undefined&&(options===null||typeof options!=="object"||Array.isArray(options)))badType("options",options);
  const opts=(options??{}) as Record<string,unknown>;
  function binary(value:unknown,label:string){
    if(typeof value==="string")badType(label,value);
    return api.bytes(value);
  }
  const values:Record<string,unknown>=Object.create(null);
  for(const field of ["digest","cipher","iv","customization","salt","outputLength"]){
    const value=opts[field];
    if(value===undefined)continue;
    const label="options."+field;
    if(field==="digest"||field==="cipher")values[field]=nameOf(label,value);
    else if(field==="outputLength"){
      if(typeof value!=="number")badType(label,value);
      if(!Number.isInteger(value)||value<0||value>0xffffffff){
        throw Object.assign(new RangeError("Invalid MAC output length"),{code:"ERR_OUT_OF_RANGE"});
      }
      values[field]=value;
    }else values[field]=binary(value,label);
  }
  const secret=api.secret(key);
  const raw=secret?undefined:binary(key,"key");
  if(!names.includes(name))failure("ERR_CRYPTO_INVALID_MAC","Invalid MAC algorithm");
  const alg=name.replace("kmac-","kmac");
  const allowed=optionsByName[alg]!;
  for(const field of Object.keys(values))if(!allowed.includes(field))badValue("options."+field);
  const {digest,cipher,iv,customization,salt,outputLength}=values as {
    digest?:string,cipher?:string,iv?:Uint8Array,customization?:Uint8Array,salt?:Uint8Array,outputLength?:number
  };
  const sync=api.sync;
  if(alg==="hmac"){
    if(!digest)badValue("options.digest");
    let kind:string;
    try{kind=api.digest(digest)}catch{unsupported()}
    if(kind.startsWith("shake"))unsupported();
    const id=secret?sync("hmac.key.new",[secret.id,kind]):sync("hmac.new",[kind],raw);
    return {id:id as number,gmac:false};
  }
  if(alg==="cmac"||alg==="gmac"){
    if(!cipher)badValue("options.cipher");
    if(alg==="gmac"&&!iv)badValue("options.iv");
    const normalized=cipher.replace(/^aes(128|192|256)$/,"aes-$1-cbc");
    const match=/^aes-(128|192|256)-(cbc|gcm|ctr|ecb)$/.exec(normalized);
    if(!match)unsupported();
    if(match[2]!== (alg==="gmac"?"gcm":"cbc"))failure("ERR_OSSL_INVALID_MODE","Invalid cipher mode");
    if((secret?.length??raw?.length)!==Number(match[1])/8){
      failure(alg==="gmac"?"ERR_OSSL_INVALID_KEY_LENGTH":"ERR_OSSL_EVP_INVALID_KEY_LENGTH","Invalid key length");
    }
    if(alg==="gmac"){
      // GMAC is the authentication tag of AES-GCM with no plaintext.
      const id=sync("cipher.new",{name:normalized,encrypt:true,key:secret?.id},raw,iv);
      return {id:id as number,gmac:true};
    }
  }
  if(alg==="siphash"&&outputLength===0)badValue("options.outputLength");
  const defaultSize=alg==="kmac256"||alg==="blake2bmac"?64:alg==="siphash"?16:32;
  try{
    const id=sync("mac.new",[secret?.id,alg,outputLength??defaultSize],raw,customization,salt);
    return {id:id as number,gmac:false};
  }catch(e){
    if((e as NodeJS.ErrnoException).code==="ERR_CRYPTO_OPERATION_FAILED")
      failure("ERR_CRYPTO_OPERATION_FAILED","Failed to initialize MAC");
    throw e;
  }
}

export function macFactory(api:Bridge){
  function drop({id,gmac}:Handle){api.sync(gmac?"cipher.drop":"hash.drop",[id])}
  const clean=typeof FinalizationRegistry==="function"?new FinalizationRegistry<Handle>(h=>{try{drop(h)}catch{}}):null;
  class Mac extends Transform {
    #handle:Handle|undefined;
    constructor(algorithm:unknown,key:unknown,options:unknown){
      const handle=nativeHandle(api,algorithm,key,options);
      try{super(options as TransformOptions|undefined)}catch(e){drop(handle);throw e}
      this.#handle=handle;
      clean?.register(this,handle,this);
    }
    #current(){
      if(!this.#handle)failure("ERR_CRYPTO_MAC_FINALIZED","MAC already finalized");
      return this.#handle;
    }
    update(data:unknown,enc?:unknown){
      const h=this.#current();
      let input:BufferEncoding|undefined;
      if(typeof data==="string"){
        input=encoding(enc,false);
        if(input==="hex"&&data.length%2)badValue("encoding");
      }else if(!ArrayBuffer.isView(data))badType("data",data);
      try{api.sync(h.gmac?"cipher.aad":"hash.update",[h.id],api.bytes(data,input))}
      catch(e){this.#handle=undefined;clean?.unregister(this);drop(h);throw e}
      return this;
    }
    final(enc?:unknown){
      const h=this.#current();
      const out=encoding(enc,true);
      this.#handle=undefined;
      clean?.unregister(this);
      const raw=api.sync(h.gmac?"cipher.final":"hash.digest",h.gmac?[h.id,16]:[h.id]) as Uint8Array;
      const result=Buffer.from(raw.buffer,raw.byteOffset,raw.byteLength);
      return out?result.toString(out):result;
    }
    override _transform(data:unknown,enc:BufferEncoding,done:TransformCallback){
      try{this.update(data,enc)}catch(e){done(e as Error);return}
      done();
    }
    override _flush(done:TransformCallback){
      try{const tag=this.final();if(tag.length)this.push(tag)}catch(e){done(e as Error);return}
      done();
    }
  }
  return function createMac(algorithm:unknown,key:unknown,options?:unknown){return new Mac(algorithm,key,options)};
}
