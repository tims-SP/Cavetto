// Spec: docs/specs/node-compat.md
import {invalidType} from "./module-errors.ts";
import {received} from "./argument-errors.ts";

interface ResolveContext {
  parentURL:string|undefined;
  importAttributes?:Record<string,string>|undefined;
  conditions:readonly string[];
}
interface LoadContext {
  format?:string|undefined;
  importAttributes?:Record<string,string>|undefined;
  conditions:readonly string[];
}
export interface ResolveResult {
  url:string;
  format?:string|undefined;
  shortCircuit?:boolean;
  importAttributes?:Record<string,string>|undefined;
}
export interface LoadResult {
  format?:string|undefined;
  source?:string|ArrayBuffer|ArrayBufferView|null;
  shortCircuit?:boolean;
}
type Next<C,T> = (key:string,context?:Partial<C>)=>T;
type Hook<C,T> = (key:string,context:C,next:Next<C,T>)=>T;
type Hooks = {
  resolve?:Hook<ResolveContext,ResolveResult>;
  load?:Hook<LoadContext,LoadResult>;
};
const registry:ModuleHooks[]=[];
const hookId=Symbol("kModuleHooksIdKey");
let serial=0;
class ModuleHooks {
  readonly resolve:Hooks["resolve"];
  readonly load:Hooks["load"];
  readonly [hookId]:symbol;
  constructor(resolve:Hooks["resolve"],load:Hooks["load"]){
    this.resolve=resolve;
    this.load=load;
    this[hookId]=Symbol("module-hook-"+serial++);
    if(resolve || load)registry.push(this);
    Object.freeze(this);
  }
  deregister(){
    const id=this[hookId];
    const index=registry.findIndex(entry=>entry[hookId]===id);
    if(index>=0)registry.splice(index,1);
  }
}
// Keep the public constructor name when the bootstrap is minified.
Object.defineProperty(ModuleHooks,"name",{value:"ModuleHooks",configurable:true});

export function registerHooks(hooks:Hooks) {
  const {resolve,load}=hooks;
  if(resolve && typeof resolve!=="function")throw invalidType("hooks.resolve","function",resolve);
  if(load && typeof load!=="function")throw invalidType("hooks.load","function",load);
  return new ModuleHooks(resolve,load);
}

Object.defineProperty(registerHooks,"name",{value:"registerHooks",configurable:true});

function invalid(hook:string,key:string,expected:string,value:unknown):never{
  const message='Expected '+expected+' to be returned for the "'+key+'" from the "'+hook+'" hook but got '+received(value)+'.';
  throw Object.assign(new TypeError(message),{code:'ERR_INVALID_RETURN_PROPERTY_VALUE'});
}

// Take a separate chain snapshot for every dispatch. A nested require must
// have its own nextStep cursor and may register or remove hooks.
function chain<C extends object,T extends {shortCircuit?:boolean}>(
  phase:"resolve"|"load", key:string, context:C, hooks:(Hook<C,T>|undefined)[],
  fallback:(key:string,ctx:C)=>T, validate:(key:string,result:T,fromDefault:boolean)=>T,
){
  if(!hooks.some(Boolean))return fallback(key,context);
  function dispatch(index:number,k:string,ctx:C):T {
    while(index>=0 && !hooks[index])index--;
    if(index<0)return validate(k,fallback(k,ctx),true);
    const hook=hooks[index]!;
    let called=false;
    const next:Next<C,T>=function nextStep(nextKey,override){
      called=true;
      return dispatch(index-1,nextKey,override && override!==ctx?Object.assign(ctx,override):ctx);
    };
    const result=hook(k,ctx,next);
    if(!called){
      const {shortCircuit}=result;
      if(!shortCircuit)invalid(phase,"shortCircuit","true",shortCircuit);
    }
    return validate(k,result,false);
  }
  return dispatch(hooks.length-1,key,context);
}
export function resolveHooks(spec:string,ctx:ResolveContext,resolve:(id:string,c:ResolveContext)=>ResolveResult){
  return chain("resolve",spec,ctx,registry.map(h=>h.resolve),resolve,(_key,result)=>{
    const {url,format,importAttributes}=result;
    if(typeof url!=="string")invalid("resolve","url","a URL string",url);
    if(format && typeof format!=="string")invalid("resolve","format","a string",format);
    if(importAttributes && typeof importAttributes!=="object")
      invalid("resolve","importAttributes","an object",importAttributes);
    // Each outer hook sees only the validated resolution fields, never
    // arbitrary properties or accessors from its predecessor.
    return Object.assign(Object.create(null) as ResolveResult,{url,format,importAttributes});
  });
}
export function loadHooks(url:string,ctx:LoadContext,load:(url:string,c:LoadContext)=>LoadResult) {
  return chain("load",url,ctx,registry.map(h=>h.load),load,(_key,result)=>{
    if(result.format!==undefined && typeof result.format!=="string")invalid("load","format","a string",result.format);
    const {source}=result;
    if(source!=null && typeof source!=="string" && !(source instanceof ArrayBuffer) && !ArrayBuffer.isView(source))
      invalid("load","source","a string, an ArrayBuffer, or a TypedArray",source);
    return result;
  });
}
export function hasHooks(){return registry.length!==0}
