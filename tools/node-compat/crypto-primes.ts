// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {received} from "./argument-errors.ts";

type Opts=Record<string,unknown>;
type Job=[string,unknown[],Uint8Array?,Uint8Array?];
type Callback=(error:unknown,value?:unknown)=>void;
type Bridge={
  bytes:(v:unknown)=>Uint8Array;
  ab:(data:Uint8Array)=>ArrayBuffer;
  sync:(...job:Job)=>unknown;
  asyncOp:(...job:Job)=>Promise<unknown>;
};
function typeError(name:string,expected:string,v:unknown):never{
  const kind=name.includes(".")?"property":"argument";
  throw Object.assign(new TypeError('The "'+name+'" '+kind+' must be '+expected+'. Received '+received(v)),{code:"ERR_INVALID_ARG_TYPE"});
}
function range(message:string):never{
  throw Object.assign(new RangeError(message),{code:"ERR_OUT_OF_RANGE"});
}
function int32(name:string,v:unknown,min:number){
  if(typeof v!=="number")typeError(name,"of type number",v);
  if(!Number.isInteger(v)||v<min||v>0x7fffffff){
    const condition=Number.isInteger(v)?">= "+min+" && <= 2147483647":"an integer";
    range('The value of "'+name+'" is out of range. It must be '+condition+'. Received '+v);
  }
  return v+0;
}
function options(v:unknown):Opts{
  if(v===undefined)return {};
  if(v===null||typeof v!=="object"||Array.isArray(v))typeError("options","of type object",v);
  return v as Opts;
}
function callback(options:unknown,cb:unknown):[unknown,Callback]{
  if(typeof options==="function")return [undefined,options as Callback];
  if(typeof cb!=="function")typeError("callback","of type function",cb);
  return [options,cb as Callback];
}
function generationError(e:unknown){
  const message=(e as Error).message;
  if(message?.endsWith(": bits too small"))return new Error("error:01800076:bignum routines::bits too small");
  if(message?.endsWith(": div by zero"))return new Error("error:01800067:bignum routines::div by zero");
  return e;
}
function convert(result:unknown,bigint:boolean,api:Bridge){
  const data=result as Uint8Array;
  return bigint?BigInt("0x"+Buffer.from(data.buffer,data.byteOffset,data.byteLength).toString("hex")):api.ab(data);
}
export function primeProvider(api:Bridge){
  function unsigned(name:string,value:unknown){
    if(typeof value==="bigint"){
      if(value<0n)range('The value of "'+name+'" is out of range. It must be >= 0. Received '+value+'n');
      let hex=value.toString(16);
      if(hex.length%2)hex="0"+hex;
      return Buffer.from(hex,"hex");
    }
    const expected="of type bigint or an instance of ArrayBuffer, TypedArray, Buffer, or DataView";
    if(typeof value==="string")typeError(name,expected,value);
    let data:Uint8Array;
    try{data=api.bytes(value)}catch(e){
      if((e as NodeJS.ErrnoException).code==="ERR_INVALID_ARG_TYPE")typeError(name,expected,value);
      throw e;
    }
    if(data.length>=0x4000000)throw Object.assign(new Error("bignum too long"),{code:"ERR_OSSL_BN_BIGNUM_TOO_LONG"});
    // Remove redundant leading zeros before comparing unsigned magnitudes.
    let first=0;
    while(data[first]===0)first++;
    return data.subarray(first);
  }
  function checkJob(input:Uint8Array,opts:unknown):Job{
    const {checks=0}=options(opts);
    return ["prime.check",[int32("options.checks",checks,0)],input];
  }
  function checkPrimeSync(candidate:unknown,opts:unknown={}){
    return api.sync(...checkJob(unsigned("candidate",candidate),opts));
  }
  function checkPrime(candidate:unknown,opts:unknown={},cb?:unknown){
    const input=unsigned("candidate",candidate);
    const [params,done]=callback(opts,cb);
    api.asyncOp(...checkJob(input,params)).then(result=>done(undefined,result),e=>done(e));
  }
  function generation(size:number,opts:unknown):[Job,boolean]{
    const {safe=false,bigint=false,add,rem}=options(opts);
    if(typeof safe!=="boolean")typeError("options.safe","of type boolean",safe);
    if(typeof bigint!=="boolean")typeError("options.bigint","of type boolean",bigint);
    const modulus=add===undefined?undefined:unsigned("options.add",add);
    const residue=rem===undefined?Uint8Array.of(safe?3:1):unsigned("options.rem",rem);
    if(modulus?.length){
      const bits=(modulus.length-1)*8+32-Math.clz32(modulus[0]!);
      if(bits>size)range("invalid options.add");
      if(residue.length>modulus.length||(residue.length===modulus.length&&Buffer.compare(residue,modulus)>=0))range("invalid options.rem");
    }
    return [["prime.generate",[size,safe,modulus!==undefined],modulus??new Uint8Array(),residue],bigint];
  }
  function generatePrimeSync(size:unknown,opts:unknown={}){
    const [job,bigint]=generation(int32("size",size,1),opts);
    try{return convert(api.sync(...job),bigint,api)}catch(e){throw generationError(e)}
  }
  function generatePrime(size:unknown,opts:unknown,cb?:unknown){
    const bits=int32("size",size,1);
    const [params,done]=callback(opts,cb);
    const [job,bigint]=generation(bits,params);
    api.asyncOp(...job).then(r=>done(undefined,convert(r,bigint,api)),e=>done(generationError(e)));
  }
  return {checkPrime,checkPrimeSync,generatePrime,generatePrimeSync};
}
