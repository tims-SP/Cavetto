// Spec: docs/specs/node-compat.md
// Keep points and private scalars in the Rust key table. Only export on request.
import {Buffer} from "node:buffer";
import {received} from "./argument-errors.ts";
import {callable} from "./crypto-options.ts";

const curves=new Map([
  ["prime256v1","P-256"],["secp384r1","P-384"],["secp521r1","P-521"],
  ["secp256k1","secp256k1"],["brainpoolP256r1","brainpoolP256r1"],
]);
interface Provider {
  sync(op:string,args:unknown,data?:Uint8Array):unknown;
  bytes(value:unknown,encoding?:string):Uint8Array;
  keyClean?:FinalizationRegistry<number>;
}
type Key={id:number};
type Pair={publicKey:Key,privateKey:Key};
function curveName(value:unknown){
  if(typeof value!=="string")throw Object.assign(new TypeError('The "curve" argument must be of type string. Received '+received(value)),{code:"ERR_INVALID_ARG_TYPE"});
  const curve=curves.get(value);
  if(!curve)throw Object.assign(new TypeError("Invalid EC curve name"),{code:"ERR_CRYPTO_INVALID_CURVE"});
  return curve;
}
function width(curve:string){return curve==="P-521"?66:curve==="P-384"?48:32}
function formatOf(value:unknown){
  if(!value||value==="uncompressed")return "uncompressed";
  if(value==="compressed"||value==="hybrid")return value;
  throw Object.assign(new TypeError("Invalid ECDH format: "+String(value)),{code:"ERR_CRYPTO_ECDH_INVALID_FORMAT"});
}
function failed(message:string):never{
  throw Object.assign(new Error(message),{code:"ERR_CRYPTO_OPERATION_FAILED"});
}
function invalidPoint():never{failed("Failed to convert Buffer to EC_POINT")}
function invalidPrivate():never{
  throw Object.assign(new RangeError("Private key is not valid for specified curve."),{code:"ERR_CRYPTO_INVALID_KEYTYPE"});
}
function encode(raw:Uint8Array,encoding?:string){
  const buf=Buffer.from(raw.buffer,raw.byteOffset,raw.byteLength);
  return encoding&&encoding!=="buffer"?buf.toString(encoding as BufferEncoding):buf;
}
function spec(curve:string,type:string,format="raw"){
  return {algorithm:"NODE",curve,type,format,extractable:true,usages:[]};
}
function point(raw:Uint8Array,curve:string){
  if(raw[0]!==6&&raw[0]!==7)return raw;
  // SEC1 hybrid includes the parity bit as well as the full coordinates.
  if(raw.length!==1+width(curve)*2||(raw[raw.length-1]!&1)!==(raw[0]&1))invalidPoint();
  const copy=Uint8Array.from(raw);
  copy[0]=4;
  return copy;
}

export function ecdhProvider({sync,bytes,keyClean}:Provider){
  function release(id:number){if(id)sync("key.drop",[id])}
  function importPoint(raw:Uint8Array,curve:string){
    try{return (sync("asym.import",spec(curve,"public"),point(raw,curve)) as Key).id}
    catch(e){if((e as NodeJS.ErrnoException).code==="ENOBUFS")throw e;invalidPoint()}
  }
  function exportPoint(id:number,format:string){
    const type=format==="compressed"?"raw-compressed":"raw";
    const data=sync("asym.export",{id,format:"der",type}) as Uint8Array;
    if(format==="hybrid")data[0]=6|(data[data.length-1]!&1);
    return data;
  }
  class ECDH {
    #curve:string;
    #private=0;
    #public=0;
    #mismatch=false;
    #infinity=false;
    constructor(curve:unknown){this.#curve=curveName(curve)}
    static convertKey(key:unknown,curve:unknown,inputEncoding?:string,outputEncoding?:string,format?:string){
      const name=curveName(curve);
      const data=bytes(key,inputEncoding);
      const fmt=formatOf(format);
      if(!data.length)return "";
      if(data.length===1&&data[0]===0)return encode(Uint8Array.of(0),outputEncoding);
      const id=importPoint(data,name);
      try{return encode(exportPoint(id,fmt),outputEncoding)}finally{release(id)}
    }
    #replace(priv:number,pub:number){
      keyClean?.unregister(this);
      if(this.#private!==priv)release(this.#private);
      release(this.#public);
      this.#private=priv;
      this.#public=pub;
      this.#infinity=!pub;
      this.#mismatch=false;
      if(priv)keyClean?.register(this,priv,this);
      if(pub)keyClean?.register(this,pub,this);
    }
    generateKeys(encoding?:string,format?:string){
      const pair=sync("asym.generate",spec(this.#curve,"any","pkcs8")) as Pair;
      this.#replace(pair.privateKey.id,pair.publicKey.id);
      return this.getPublicKey(encoding,format);
    }
    setPrivateKey(key:unknown,encoding?:string){
      const raw=bytes(key,encoding);
      let offset=0;
      while(raw[offset]===0)offset++;
      const len=raw.length-offset,size=width(this.#curve);
      if(!len||len>size)invalidPrivate();
      const scalar=new Uint8Array(size);
      scalar.set(raw.subarray(offset),size-len);
      let id:number;
      try{id=(sync("asym.import",spec(this.#curve,"private"),scalar) as Key).id}
      catch(e){if((e as NodeJS.ErrnoException).code==="ENOBUFS")throw e;invalidPrivate()}
      finally{scalar.fill(0)}
      let pub:Key;
      try{pub=sync("asym.public",[id]) as Key}catch(e){release(id);throw e}
      this.#replace(id,pub.id);
      return this;
    }
    setPublicKey(key:unknown,encoding?:string){
      const raw=bytes(key,encoding);
      const id=raw.length===1&&raw[0]===0?0:importPoint(raw,this.#curve);
      let mismatch=false;
      if(this.#private){
        try{
          const own=sync("asym.public",[this.#private]) as Key;
          try{mismatch=!id||!Buffer.from(exportPoint(own.id,"uncompressed")).equals(exportPoint(id,"uncompressed"))}
          finally{release(own.id)}
        }catch(e){release(id);throw e}
      }
      this.#replace(this.#private,id);
      this.#mismatch=mismatch;
      return this;
    }
    getPublicKey(encoding?:string,format?:string){
      const fmt=formatOf(format);
      if(this.#infinity)return encode(Uint8Array.of(0),encoding);
      if(!this.#public)failed("Failed to get ECDH public key");
      return encode(exportPoint(this.#public,fmt),encoding);
    }
    getPrivateKey(encoding?:string){
      if(!this.#private)failed("Failed to get ECDH private key");
      const raw=sync("asym.export",{id:this.#private,format:"der",type:"raw"}) as Uint8Array;
      let offset=0;
      while(raw[offset]===0)offset++;
      return encode(raw.subarray(offset),encoding);
    }
    computeSecret(other:unknown,inputEncoding?:string,outputEncoding?:string){
      const raw=bytes(other,inputEncoding);
      if(this.#mismatch)throw Object.assign(new RangeError("Invalid key pair"),{code:"ERR_CRYPTO_INVALID_KEYPAIR"});
      const params={curve:this.#curve,length:width(this.#curve)};
      let secret:Uint8Array|undefined;
      try{
        const peer=point(raw,this.#curve);
        if(!this.#private)release(importPoint(peer,this.#curve));
        else secret=sync("asym.derive",{id:this.#private,params},peer) as Uint8Array;
      }catch(e){
        if((e as NodeJS.ErrnoException).code==="ENOBUFS")throw e;
        throw Object.assign(new Error("Public key is not valid for specified curve"),{code:"ERR_CRYPTO_ECDH_INVALID_PUBLIC_KEY"});
      }
      if(!secret)failed("Failed to compute ECDH key");
      return encode(secret,outputEncoding);
    }
  }
  for(const method of ["computeSecret","setPrivateKey","setPublicKey","getPrivateKey","generateKeys","getPublicKey"])
    Object.defineProperty(ECDH.prototype,method,{enumerable:true});
  Object.defineProperty(ECDH,"convertKey",{enumerable:true});
  const ctor=callable(ECDH);
  Object.defineProperty(ECDH.prototype,"constructor",{value:ctor});
  return {ECDH:ctor,createECDH:(curve:unknown)=>new ECDH(curve),getCurves:()=>Array.from(curves.keys()).sort()};
}
