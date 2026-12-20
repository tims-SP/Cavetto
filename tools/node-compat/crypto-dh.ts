// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {received} from "./argument-errors.ts";
import {callable} from "./crypto-options.ts";

interface Provider {
  sync(op:string,args:unknown,a?:Uint8Array,b?:Uint8Array):unknown;
  bytes(value:unknown,encoding?:string):Uint8Array;
  keyClean?:FinalizationRegistry<number>;
}
function int32(value:number,name:string){
  if(Number.isInteger(value)&&value>=-2147483648&&value<=2147483647)return value;
  const range=Number.isInteger(value)?">= -2147483648 && <= 2147483647":"an integer";
  throw Object.assign(new RangeError('The value of "'+name+'" is out of range. It must be '+range+'. Received '+value),{code:"ERR_OUT_OF_RANGE"});
}
function invalid(name:string,value:unknown):never{
  const types=name==="key"?"of type string":"one of type number or string";
  throw Object.assign(new TypeError('The "'+name+'" argument must be '+types+' or an instance of ArrayBuffer, Buffer, TypedArray, or DataView. Received '+received(value)),{code:"ERR_INVALID_ARG_TYPE"});
}
// Preserve Node's public error fields independently of the Rust provider.
function parameterError(code:string):never{
  const library="Diffie-Hellman routines";
  const bad=code==="ERR_OSSL_DH_BAD_GENERATOR";
  const reason=bad?"bad generator":"modulus too small";
  const id=bad?"02800065":"0280007E";
  throw Object.assign(new Error("error:"+id+":"+library+"::"+reason),{library,reason,code});
}
function encoding(input:unknown){
  return typeof input==="string"&&input!=="buffer"?input:undefined;
}

export function dhProvider({sync,bytes,keyClean}:Provider){
  const handles=new WeakMap<object,number>();
  function invoke(op:string,args:unknown,a?:Uint8Array,b?:Uint8Array){
    try{return sync(op,args,a,b)}
    catch(e){
      if(e instanceof Error){
        const code=(e as NodeJS.ErrnoException).code;
        e.message=e.message.replace(/^ERR_[A-Z0-9_]+: /,"");
        if(code==="ERR_CRYPTO_INVALID_KEYLEN")throw Object.assign(new RangeError(e.message),{code});
        if(code==="ERR_OSSL_DH_BAD_GENERATOR"||code==="ERR_OSSL_DH_MODULUS_TOO_SMALL")parameterError(code);
        if(code==="ERR_OSSL_DH_MODULUS_TOO_LARGE")throw Object.assign(new TypeError("Invalid DH parameters"),{code:"ERR_INVALID_ARG_VALUE"});
      }
      throw e;
    }
  }
  function init(owner:object,param:number|string|null,p:Uint8Array|undefined,g:Uint8Array){
    const {id,verifyError}=invoke("dh.new",[param],p,g) as {id:number,verifyError:number};
    handles.set(owner,id);
    keyClean?.register(owner,id,owner);
    Object.defineProperty(owner,"verifyError",{value:verifyError,enumerable:true});
  }
  function input(name:string,value:unknown,enc:unknown){
    try{return bytes(value,encoding(enc))}
    catch(e){
      if((e as NodeJS.ErrnoException).code==="ERR_INVALID_ARG_TYPE")invalid(name,value);
      throw e;
    }
  }
  function output(owner:object,op:string,enc?:string,data?:Uint8Array){
    const raw=invoke(op,[handles.get(owner)],data) as Uint8Array;
    const buf=Buffer.from(raw.buffer,raw.byteOffset,raw.byteLength);
    return enc&&enc!=="buffer"?buf.toString(enc as BufferEncoding):buf;
  }

  const DiffieHellman=callable(class DiffieHellman {
    constructor(sizeOrKey:unknown,keyEncoding?:unknown,generator?:unknown,genEncoding?:unknown){
      const size=typeof sizeOrKey==="number"?int32(sizeOrKey,"sizeOrKey"):null;
      if(keyEncoding&&keyEncoding!=="buffer"&&
        (typeof keyEncoding!=="string"||!Buffer.isEncoding(keyEncoding))){
        genEncoding=generator;
        generator=keyEncoding;
        keyEncoding=undefined;
      }
      const prime=size===null?input("sizeOrKey",sizeOrKey,keyEncoding):undefined;
      if(!generator)generator=2;
      let g:Uint8Array;
      if(typeof generator==="number"){
        const n=int32(generator,"generator");
        if(n<2)parameterError("ERR_OSSL_DH_BAD_GENERATOR");
        g=Uint8Array.of(n>>>24,n>>>16,n>>>8,n);
      }else g=input("generator",generator,genEncoding);
      init(this,size,prime,g);
    }
  });
  const DiffieHellmanGroup=callable(class DiffieHellmanGroup {
    constructor(name:unknown){
      if(typeof name!=="string")throw Object.assign(new Error("Unknown DH group"),{code:"ERR_CRYPTO_UNKNOWN_DH_GROUP"});
      init(this,name,undefined,Uint8Array.of(2));
    }
  });
  const methods={
    generateKeys:function dhGenerateKeys(this:object,enc?:string){return output(this,"dh.generate",enc)},
    computeSecret:function dhComputeSecret(this:object,key:unknown,inEnc?:string,outEnc?:string){
      return output(this,"dh.compute",outEnc,input("key",key,inEnc));
    },
    getPrime:function dhGetPrime(this:object,enc?:string){return output(this,"dh.prime",enc)},
    getGenerator:function dhGetGenerator(this:object,enc?:string){return output(this,"dh.generator",enc)},
    getPublicKey:function dhGetPublicKey(this:object,enc?:string){return output(this,"dh.public",enc)},
    getPrivateKey:function dhGetPrivateKey(this:object,enc?:string){return output(this,"dh.private",enc)},
  };
  for(const ctor of [DiffieHellman,DiffieHellmanGroup]){
    Object.defineProperty(ctor.prototype,"constructor",{value:ctor});
    Object.assign(ctor.prototype,methods);
  }
  Object.assign(DiffieHellman.prototype,{
    setPublicKey(this:object,key:unknown,enc?:string){
      invoke("dh.setPublic",[handles.get(this)],input("key",key,enc));
      return this;
    },
    setPrivateKey(this:object,key:unknown,enc?:string){
      invoke("dh.setPrivate",[handles.get(this)],input("key",key,enc));
      return this;
    },
  });
  function createDiffieHellman(sizeOrKey:unknown,keyEncoding?:unknown,generator?:unknown,genEncoding?:unknown){
    return new DiffieHellman(sizeOrKey,keyEncoding,generator,genEncoding);
  }
  function createDiffieHellmanGroup(name:unknown){return new DiffieHellmanGroup(name)}
  return {DiffieHellman,DiffieHellmanGroup,createDiffieHellman,createDiffieHellmanGroup,getDiffieHellman:createDiffieHellmanGroup};
}
