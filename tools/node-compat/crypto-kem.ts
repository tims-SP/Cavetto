// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {received} from "./argument-errors.ts";

interface Provider {
  sync(op:string,args:unknown,data?:Uint8Array):Uint8Array;
  keyOp(id:number,usage:string,op:string,args:unknown,data?:Uint8Array):Promise<Uint8Array>;
  bytes(value:unknown):Uint8Array;
  resolveKey(key:unknown,privateOnly:boolean):number;
}
function invalid(name:string,expected:string,value:unknown):never{
  throw Object.assign(new TypeError('The "'+name+'" argument must be '+expected+'. Received '+received(value)),{code:"ERR_INVALID_ARG_TYPE"});
}
function unpack(raw:Uint8Array){
  const size=raw[0]!*256+raw[1]!;
  if(!size||raw.length<=size+2)throw new Error("Invalid encapsulation response");
  // The ciphertext must not expose the secret via its backing ArrayBuffer.
  const sharedKey=Buffer.from(raw.subarray(2,2+size));
  raw.fill(0,2,2+size);
  return {sharedKey,ciphertext:Buffer.from(raw.subarray(2+size))};
}
function failure(error:unknown,async:boolean){
  if(error instanceof Error&&(error as NodeJS.ErrnoException).code==="ERR_CRYPTO_OPERATION_FAILED"){
    if(async)return new Error("Deriving bits failed");
    error.message=error.message.replace(/^ERR_CRYPTO_OPERATION_FAILED: /,"");
  }
  return error;
}

export function kemProvider({sync,keyOp,bytes,resolveKey}:Provider){
  function perform(key:unknown,decap:boolean,ciphertext:unknown,callback:unknown){
    if(callback!==undefined&&typeof callback!=="function")invalid("callback","of type function",callback);
    const id=resolveKey(key,decap);
    let input:Uint8Array|undefined;
    if(decap){
      try{input=bytes(ciphertext)}
      catch(e){
        if((e as NodeJS.ErrnoException).code==="ERR_INVALID_ARG_TYPE")
          invalid("ciphertext","of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView",ciphertext);
        throw e;
      }
    }
    const op=decap?"asym.decapsulate":"asym.encapsulate";
    const result=(raw:Uint8Array)=>decap?Buffer.from(raw.buffer,raw.byteOffset,raw.byteLength):unpack(raw);
    if(callback===undefined){
      try{return result(sync(op,{id,params:{}},input))}
      catch(e){throw failure(e,false)}
    }
    keyOp(id,decap?"decapsulateBits":"encapsulateBits",op,{},input)
      .then(result).then(value=>callback(null,value),error=>callback(failure(error,true)));
  }
  function encapsulate(key:unknown,callback?:unknown){return perform(key,false,undefined,callback)}
  function decapsulate(key:unknown,ciphertext:unknown,callback?:unknown){return perform(key,true,ciphertext,callback)}
  return {encapsulate,decapsulate};
}
