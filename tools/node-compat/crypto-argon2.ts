// Spec: docs/specs/node-compat.md
// Only validation and marshalling live here. Binary inputs stay out of JSON.
import {received} from "./argument-errors.ts";

type Bytes=(v:unknown)=>Uint8Array;
type Params=Record<string,unknown>;
const max=0xffffffff;
const variants=["argon2d","argon2i","argon2id"];
export function canonical(name?:string) {
  const lower=name?.toLowerCase();
  return lower && variants.includes(lower)?"A"+lower.slice(1):undefined;
}
function typeError(key:string,expected:string,value:unknown):never {
  const kind=key.includes(".")?"property":"argument";
  throw Object.assign(new TypeError('The "'+key+'" '+kind+' must be '+expected+'. Received '+received(value)),{code:"ERR_INVALID_ARG_TYPE"});
}
function integer(name:string,value:unknown,min:number,limit=max) {
  if(typeof value!=="number") typeError(name,"of type number",value);
  const range=Number.isInteger(value)?">= "+min+" && <= "+limit:"an integer";
  if(!Number.isInteger(value)||value<min||value>limit) {
    throw Object.assign(new RangeError('The value of "'+name+'" is out of range. It must be '+range+'. Received '+value),{code:"ERR_OUT_OF_RANGE"});
  }
  return value;
}
export function parameters(algorithm:string,p:Params,bytes:Bytes) {
  if(typeof algorithm!=="string") typeError("algorithm","of type string",algorithm);
  if(!variants.includes(algorithm)) {
    throw Object.assign(new TypeError("The argument 'algorithm' must be one of: 'argon2d', 'argon2i', 'argon2id'. Received '"+algorithm+"'"),{code:"ERR_INVALID_ARG_VALUE"});
  }
  if(!p||typeof p!=="object"||Array.isArray(p)) typeError("parameters","of type object",p);
  const {parallelism,tagLength,memory,passes}=p;
  function input(name:string,optional=false) {
    const value=p[name];
    if(optional && value===undefined) return new Uint8Array();
    try {return bytes(value)} catch {
      typeError("parameters."+name,"of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView",value);
    }
  }
  const message=input("message"),nonce=input("nonce");
  integer("parameters.nonce.byteLength",nonce.byteLength,8);
  const lanes=integer("parameters.parallelism",parallelism,1,0xffffff);
  const size=integer("parameters.tagLength",tagLength,4);
  const cost=integer("parameters.memory",memory,8*lanes);
  const rounds=integer("parameters.passes",passes,1);
  return [algorithm,[lanes,size,cost,rounds],message,nonce,input("secret",true),input("associatedData",true)] as const;
}

function operation(message:string):never {
  throw new DOMException(message,"OperationError");
}
function unsigned(key:string,value:unknown,limit=max) {
  const n=Math.trunc(Number(value));
  if(!Number.isFinite(n)||n<0||n>limit) {
    throw Object.assign(new TypeError("Failed to normalize algorithm: "+key+" in passed algorithm is outside the expected range of 0 to "+limit+"."),{code:"ERR_OUT_OF_RANGE"});
  }
  return n;
}
export function webParameters(p:Params,bits:number|null,bytes:Bytes) {
  function input(key:string,optional=false) {
    const value=p[key];
    if(optional && value===undefined) return new Uint8Array();
    if(typeof value==="string") typeError(key,"a BufferSource",value);
    try {return bytes(value)} catch {typeError(key,"a BufferSource",value)}
  }
  const nonce=input("nonce");
  if(nonce.byteLength<8) operation("nonce must be at least 8 bytes");
  const lanes=unsigned("parallelism",p.parallelism);
  if(lanes===0||lanes>0xffffff) operation("parallelism must be > 0 and <= 16777215");
  const memory=unsigned("memory",p.memory);
  if(memory<8*lanes) operation("memory must be at least 8 times the degree of parallelism");
  const passes=unsigned("passes",p.passes);
  if(passes===0) operation("passes must be > 0");
  if(p.version!==undefined) {
    const version=unsigned("version",p.version,255);
    if(version!==0x13) operation(version+" is not a valid Argon2 version");
  }
  const secret=input("secretValue",true),ad=input("associatedData",true);
  if(bits==null) operation("length cannot be null");
  const length=unsigned("length",bits);
  if(length%8) operation("length must be a multiple of 8");
  if(length<32) operation("length must be >= 32");
  return [[lanes,length/8,memory,passes],undefined,nonce,secret,ad] as const;
}
