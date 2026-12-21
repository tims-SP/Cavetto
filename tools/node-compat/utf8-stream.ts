// Spec: docs/specs/node-compat.md
// Private bindings for the vendored Node 24 Utf8Stream. The public fs object
// is resolved by the native bootstrap, including application-local overrides.
import {inspect} from "node:util";
import {received} from "./argument-errors.ts";
import {rpc} from "./bridge.cjs";

export const primordials=Object.freeze({
  ArrayPrototypePush:Function.prototype.call.bind(Array.prototype.push),
  ArrayPrototypeUnshift:Function.prototype.call.bind(Array.prototype.unshift),
  MathMax:Math.max, Symbol, SymbolDispose:Symbol.dispose,
});
export const kEmptyObject=Object.freeze(Object.create(null));
export const isArrayBufferView=ArrayBuffer.isView;
export function sleep(ms:number) {
  if(ms!==100) throw new RangeError("Unexpected synchronous retry interval");
  rpc("fs_retry_delay");
}

function subject(name:string) {
  return '"'+name+'" '+(name.includes(".")?"property":"argument");
}
class InvalidType extends TypeError {
  readonly code="ERR_INVALID_ARG_TYPE";
  constructor(name:string,expected:string|string[],value:unknown) {
    const description=typeof expected==="string"?"of type "+expected:
      expected[0]==="Buffer"?"an instance of Buffer, TypedArray, or DataView":"one of type "+expected.join(" or ");
    super("The "+subject(name)+" must be "+description+". Received "+received(value));
  }
}
class InvalidValue extends TypeError {
  readonly code="ERR_INVALID_ARG_VALUE";
  static RangeError=class extends RangeError {
    readonly code="ERR_INVALID_ARG_VALUE";
    constructor(name:string,value:unknown,reason:string){
      super("The argument '"+name+"' "+reason+". Received "+inspect(value));
    }
  };
}
class InvalidState extends Error {
  readonly code="ERR_INVALID_STATE";
  constructor(message:string){super("Invalid state: "+message);}
}
class OperationFailed extends Error {
  readonly code="ERR_OPERATION_FAILED";
  constructor(message:string){super("Operation failed: "+message);}
}
export const codes={
  ERR_INVALID_ARG_TYPE:InvalidType,ERR_INVALID_ARG_VALUE:InvalidValue,
  ERR_INVALID_STATE:InvalidState,ERR_OPERATION_FAILED:OperationFailed,
};

function check(type:string) {
  return (value:unknown,name:string)=>{
    if(typeof value!==type) throw new InvalidType(name,type,value);
  };
}
export const validateString=check("string");
export const validateBoolean=check("boolean");
export const validateFunction=check("function");
export function validateObject(value:unknown,name:string) {
  if(value===null || typeof value!=="object" || Array.isArray(value)) throw new InvalidType(name,"object",value);
}
export function validateOneOf(value:unknown,name:string,list:unknown[]) {
  if(!list.includes(value)) {
    const choices=list.map(x=>inspect(x)).join(", ");
    throw new InvalidValue("The property '"+name+"' must be one of: "+choices+". Received "+inspect(value));
  }
}
export function validateUint32(value:unknown,name:string) {
  if(typeof value!=="number") throw new InvalidType(name,"number",value);
  if(!Number.isInteger(value)||value<0||value>0xffffffff) {
    const expected=Number.isInteger(value)?">= 0 && <= 4294967295":"an integer";
    throw Object.assign(new RangeError('The value of "'+name+'" is out of range. It must be '+expected+'. Received '+value),{code:"ERR_OUT_OF_RANGE"});
  }
}
