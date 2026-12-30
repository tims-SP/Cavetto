// Spec: docs/specs/node-compat.md
import {MockTimers} from "./mock-timers.ts";
import {invalidState} from "./mock-clock.ts";
import {received} from "./argument-errors.ts";

export function invalid(name:string, expected:string, actual:unknown):never {
  const kind = name.includes(".") ? "property" : "argument";
  throw Object.assign(new TypeError(`The "${name}" ${kind} must be ${expected}. Received ${received(actual)}`),
    {code:"ERR_INVALID_ARG_TYPE"});
}
function bad(message:string):never {
  throw Object.assign(new TypeError(message),{code:"ERR_INVALID_ARG_VALUE"});
}
export function integer(value:unknown, name:string, min:number):asserts value is number {
  if (typeof value !== "number") invalid(name,"of type number",value);
  if (!Number.isSafeInteger(value) || value<min) {
    throw Object.assign(new RangeError(`The value of "${name}" is out of range. It must be >= ${min}. Received ${value}`),
      {code:"ERR_OUT_OF_RANGE"});
  }
}
type Callable = (...args:unknown[])=>unknown;
type Options = {getter?:boolean; setter?:boolean; times?:number};
type Call = {arguments:unknown[]; this:unknown; target:Callable|undefined; error:unknown; result:unknown; stack:Error};
type Restore = ()=>void;
function callable(value:unknown, name:string):asserts value is Callable {
  if (typeof value!=="function") invalid(name,"of type function",value);
}
function functionTimes(input:Options) {
  if (!input || typeof input!=="object" || Array.isArray(input)) invalid("options","of type object",input);
  const {times=Infinity}=input;
  if (times!==Infinity) integer(times,"options.times",1);
  return times;
}
function descriptor(obj:object, key:string|symbol, name:string) {
  if (!obj || (typeof obj!=="object" && typeof obj!=="function")) invalid("object","of type object",obj);
  if (typeof key!=="string" && typeof key!=="symbol") invalid(name,"one of type string or symbol",key);
  for (let owner: object|null=obj;owner;owner=Object.getPrototypeOf(owner)) {
    const desc=Object.getOwnPropertyDescriptor(owner,key);
    if (desc) return desc;
  }
  return bad(`The argument '${name}' must exist. Received ${String(key)}`);
}

export class MockFunctionContext {
  #calls:Call[]=[];
  #once=new Map<number,Callable>();
  #impl:Callable;
  #restore:Restore;
  constructor(original:Callable, implementation:Callable, restore?:Restore) {
    this.#impl=implementation;
    this.#restore=restore ?? (()=>{this.#impl=original;});
  }
  get calls() { return this.#calls.slice(); }
  callCount() { return this.#calls.length; }
  mockImplementation(fn:Callable) { callable(fn,"implementation"); this.#impl=fn; }
  mockImplementationOnce(fn:Callable, index?:number|null) {
    callable(fn,"implementation");
    const next=this.#calls.length;
    const call=index ?? next;
    integer(call,"onCall",next);
    this.#once.set(call,fn);
  }
  resetCalls() { this.#calls.length=0; }
  restore() { this.#restore(); }

  static wrap(original:Callable, impl:Callable, times?:number, restore?:Restore) {
    callable(original,"original");
    callable(impl,"implementation");
    const context=new MockFunctionContext(original,impl,restore);
    const invoke=(receiver:unknown,args:unknown[],newTarget?:Function) => {
      const index=context.#calls.length;
      const fn=context.#once.get(index) ?? context.#impl;
      if (index+1===times) context.restore();
      context.#once.delete(index);
      const call:Call=Object.assign(Object.create(null) as Call, {
        arguments:args, this:receiver, target:newTarget ? original : undefined,
        error:undefined, result:undefined, stack:new Error()
      });
      try {
        if (newTarget) call.this=call.result=Reflect.construct(fn,args,newTarget);
        else call.result=Reflect.apply(fn,receiver,args);
        return call.result;
      } catch(error) {
        call.error=error;
        throw error;
      } finally {
        context.#calls.push(call);
      }
    };
    const proxy=new Proxy(original,{
      get(target,key,receiver) { return key==="mock" ? context : Reflect.get(target,key,receiver); },
      apply(_target,receiver,args) { return invoke(receiver,args); },
      construct(_target,args,newTarget) { return invoke(undefined,args,newTarget) as object; },
    });
    return {context,proxy};
  }
}

type Access = {type:"get"|"set";value:unknown;stack:Error};
class MockPropertyContext {
  #accesses:Access[]=[];
  #once=new Map<number,unknown>();
  #value:unknown;
  #restore:Restore;
  #writable:boolean;
  constructor(value:unknown,writable:boolean,restore:Restore) {
    this.#value=value;
    this.#restore=restore;
    this.#writable=writable;
  }
  get accesses() { return this.#accesses.slice(); }
  accessCount() { return this.#accesses.length; }
  resetAccesses() { this.#accesses.length=0; }
  restore() { this.#restore(); }
  #access(type:Access["type"], value:unknown) {
    const index=this.#accesses.length;
    if (this.#once.has(index)) {
      value=this.#once.get(index);
      this.#once.delete(index);
    }
    this.#accesses.push(Object.assign(Object.create(null) as Access, {type,value,stack:new Error()}));
    return value;
  }
  mockImplementation(value:unknown) {
    if (!this.#writable) bad("The property is not writable");
    this.#value=this.#access("set",value);
  }
  mockImplementationOnce(value:unknown,index?:number|null) {
    const next=this.#accesses.length;
    const access=index ?? next;
    integer(access,"onAccess",next);
    this.#once.set(access,value);
  }
  static install(obj:object,key:string|symbol,desc:PropertyDescriptor,value:unknown) {
    const context=new MockPropertyContext(value,!!desc.writable,()=>Object.defineProperty(obj,key,desc));
    Object.defineProperty(obj,key,{
      enumerable:!!desc.enumerable,configurable:true,
      get() { return context.#access("get",context.#value); },
      set:context.mockImplementation.bind(context),
    });
    const proxy=new Proxy(obj,{
      get(target,key,receiver) { return key==="mock" ? context : Reflect.get(target,key,receiver); },
    });
    return {context,proxy};
  }
}

const restoreFunction=MockFunctionContext.prototype.restore;
const restoreProperty=MockPropertyContext.prototype.restore;
const resetTimers=MockTimers.prototype.reset;
const apply=Reflect.apply;

// Keep the runner's teardown off the public, mockable tracker and its constructor.
export let cleanupMocks: (tracker: MockTracker) => void;

export class MockTracker {
  #timers:MockTimers|undefined;
  get timers() { return this.#timers ??= new MockTimers(); }
  #tracked: Restore[]=[];
  #closing=false;
  #checkOpen() {
    if (this.#closing) invalidState("Cannot create mocks during test cleanup");
  }
  fn(original:Callable|Options=function original(){},impl:Callable|Options=original,opts:Options={__proto__:null} as Options) {
    this.#checkOpen();
    if (original!==null && typeof original==="object") { opts=original; original=function original(){}; impl=original; }
    else if (impl!==null && typeof impl==="object") { opts=impl; impl=original; }
    callable(original,"original");
    callable(impl,"implementation");
    const {context,proxy}=MockFunctionContext.wrap(original,impl,functionTimes(opts));
    this.#tracked.push(restoreFunction.bind(context));
    return proxy;
  }
  method(obj:object,key:string|symbol,impl?:Callable|Options,opts:Options={}) {
    this.#checkOpen();
    if (typeof key!=="string" && typeof key!=="symbol") invalid("methodName","one of type string or symbol",key);
    if (typeof obj!=="function" && (!obj || typeof obj!=="object" || Array.isArray(obj))) invalid("object","of type object",obj);
    if (impl!==null && typeof impl==="object") { opts=impl; impl=undefined; }
    if (impl!==undefined) callable(impl,"implementation");
    if (!opts || typeof opts!=="object" || Array.isArray(opts)) invalid("options","of type object",opts);
    const {getter=false,setter=false,times=Infinity}=opts;
    if (typeof getter!=="boolean") invalid("options.getter","of type boolean",getter);
    if (typeof setter!=="boolean") invalid("options.setter","of type boolean",setter);
    if (times!==Infinity) integer(times,"options.times",1);
    if (getter && setter) bad("The property 'options.setter' cannot be used with 'options.getter'");
    const desc=descriptor(obj,key,"methodName");
    const part=getter ? "get" : setter ? "set" : "value";
    const original:unknown=desc[part];
    if (typeof original!=="function") bad("The argument 'methodName' must be a method");
    if (!desc.configurable && !desc.writable) throw new TypeError("Cannot redefine property: "+String(key));
    const {context,proxy}=MockFunctionContext.wrap(original as Callable,impl===undefined ? original as Callable : impl,
      times,()=>Object.defineProperty(obj,key,desc));
    Object.defineProperty(obj,key,{...desc,[part]:proxy});
    this.#tracked.push(restoreFunction.bind(context));
    return proxy;
  }
  #accessor(kind:"getter"|"setter",obj:object,key:string|symbol,impl?:Callable|Options,opts:Options={}) {
    if (impl!==null && typeof impl==="object") { opts=impl; impl=undefined; }
    else if (!opts || typeof opts!=="object" || Array.isArray(opts)) invalid("options","of type object",opts);
    const {[kind]:flag=true}=opts;
    if (flag===false) bad(`The property 'options.${kind}' cannot be false`);
    return this.method(obj,key,impl,{__proto__:null,...opts,[kind]:flag} as Options);
  }
  getter(obj:object,key:string|symbol,impl?:Callable|Options,opts?:Options) {
    return this.#accessor("getter",obj,key,impl,opts);
  }
  setter(obj:object,key:string|symbol,impl?:Callable|Options,opts?:Options) {
    return this.#accessor("setter",obj,key,impl,opts);
  }
  property(obj:object,key:string|symbol,value?:unknown) {
    this.#checkOpen();
    if (!obj || typeof obj!=="object" || Array.isArray(obj)) invalid("object","of type object",obj);
    if (typeof key!=="string" && typeof key!=="symbol") invalid("propertyName","one of type string or symbol",key);
    const desc=Object.getOwnPropertyDescriptor(obj,key);
    if (!desc || !Object.hasOwn(desc,"value")) bad("The argument 'propertyName' must be a data property");
    const result=MockPropertyContext.install(obj,key,desc,arguments.length>2 ? value : desc.value);
    this.#tracked.push(restoreProperty.bind(result.context));
    return result.proxy;
  }
  restoreAll() {
    // A restore trap can call reset() and replace the array mid-iteration.
    for (let i=0;i<this.#tracked.length;i++) this.#tracked[i]!();
  }
  reset() {
    // A scope restore may still need the active timer descriptors.
    if (this.#closing) return;
    this.restoreAll();
    this.#timers?.reset();
    this.#tracked=[];
  }
  static {
    cleanupMocks=tracker=>{
      // Detach this scope's work before calling user traps. A nested reset
      // cannot remove pending restores or extend the work during timer cleanup.
      const tracked=tracker.#tracked;
      tracker.#tracked=[];
      tracker.#closing=true;
      let failure: {error: unknown}|undefined;
      try {
        for (let i=0;i<tracked.length;i++) {
          try { tracked[i]!(); } catch (error) { failure ??= {error}; }
        }
        if (tracker.#timers) {
          try { apply(resetTimers,tracker.#timers,[]); }
          catch (error) { failure ??= {error}; }
        }
      } finally {
        tracker.#closing=false;
      }
      if (failure) throw failure.error;
    };
  }
}
