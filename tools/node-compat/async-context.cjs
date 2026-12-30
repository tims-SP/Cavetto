// Real native Promise job capture/restoration; no Promise monkey patch.
// The snapshot is private to the runtime and immutable by convention.
const swap=globalThis.__cavettoAsyncSwap;
delete globalThis.__cavettoAsyncSwap;
if(typeof swap!=='function')throw Error('Missing native async context provider');
swap(new Map());
const snapshot=()=>swap();
function scope(s,fn,receiver,args){const old=swap(s);try{return Reflect.apply(fn,receiver,args)}finally{swap(old)}}
function bind(fn,receiver){if(typeof fn!=='function')throw Object.assign(TypeError('callback must be a function'),{code:'ERR_INVALID_ARG_TYPE'});const s=snapshot();return function(...args){return scope(s,fn,receiver===undefined?this:receiver,args)}}
class AsyncLocalStorage{
 #default;
 #name;
 constructor(options) {
   this.#default=options?.defaultValue;
   const name=options?.name;
   this.#name=name===undefined?'':String(name);
 }
 get name(){return this.#name}
 getStore(){const m=snapshot();return m.has(this)?m.get(this):this.#default}
 enterWith(store){const m=new Map(snapshot());m.set(this,store);swap(m)}
 #restore(had,old){const m=new Map(snapshot());if(had)m.set(this,old);else m.delete(this);swap(m)}
 run(store,fn,...args){if(typeof fn!=='function')throw Object.assign(TypeError('callback'),{code:'ERR_INVALID_ARG_TYPE'});const prev=snapshot(),had=prev.has(this),old=prev.get(this);if(Object.is(had?old:this.#default,store))return Reflect.apply(fn,null,args);this.enterWith(store);try{return Reflect.apply(fn,null,args)}finally{this.#restore(had,old)}}
 exit(fn,...args){return this.run(undefined,fn,...args)}
 disable(){const m=new Map(snapshot());m.delete(this);swap(m)}
 withScope(store){const prev=snapshot(),had=prev.has(this),old=prev.get(this);this.enterWith(store);let disposed=false;const dispose=()=>{if(!disposed){disposed=true;this.#restore(had,old)}};return {dispose,[Symbol.dispose]:dispose}}
 static bind(fn){return AsyncResource.bind(fn)}
 static snapshot(){return AsyncLocalStorage.bind((fn,...args)=>fn(...args))}
}
// Only resources explicitly created by the adapter participate in hook events.
// Promise context itself is carried by SpiderMonkey's native job queue.
const currentResource = Symbol("executionResource");
const root = {};
let next = 2;
const hooks = new Set();
function invalid(message) {
  return Object.assign(new TypeError(message), {code: "ERR_INVALID_ARG_TYPE"});
}
function createHook(callbacks) {
  if (!callbacks || typeof callbacks !== "object") throw invalid("expected hook callbacks");
  const registered = {};
  for (const key of ["init", "before", "after", "destroy", "promiseResolve"]) {
    if (callbacks[key] === undefined) continue;
    if (typeof callbacks[key] !== "function") {
      throw Object.assign(new TypeError("hook." + key + " must be a function"), {code: "ERR_ASYNC_CALLBACK"});
    }
    registered[key] = callbacks[key];
  }
  return {
    enable() { hooks.add(registered); return this; },
    disable() { hooks.delete(registered); return this; },
  };
}
function emit(key, ...args) {
  for (const hook of [...hooks]) hook[key]?.(...args);
}
function executionAsyncResource() { return snapshot().get(currentResource) ?? root; }
function executionAsyncId() { return snapshot().get(currentResource)?.asyncId() ?? 1; }
function triggerAsyncId() { return snapshot().get(currentResource)?.triggerAsyncId() ?? 0; }

class AsyncResource {
  #scope = new Map(snapshot());
  #id = next++;
  #trigger;
  #destroyed = false;
  constructor(type, options = {}) {
    if (typeof type !== "string") throw invalid("type must be a string");
    if (type === "" && hooks.size > 0) {
      throw Object.assign(new TypeError("type must not be empty"), {code: "ERR_ASYNC_TYPE"});
    }
    this.#trigger = typeof options === "number" ? options : options.triggerAsyncId ?? executionAsyncId();
    if (!Number.isSafeInteger(this.#trigger) || this.#trigger < -1) {
      throw Object.assign(new RangeError("invalid triggerAsyncId"), {code: "ERR_INVALID_ASYNC_ID"});
    }
    this.#scope.set(currentResource, this);
    emit("init", this.#id, type, this.#trigger, this);
  }
  static bind(fn, type, receiver) {
    return new this(type || fn.name || "bound-anonymous-fn").bind(fn, receiver);
  }
  bind(fn, receiver) {
    if (typeof fn !== "function") throw invalid("callback must be a function");
    const resource = this;
    const bound = function(...args) {
      return resource.runInAsyncScope(fn, receiver === undefined ? this : receiver, ...args);
    };
    Object.defineProperty(bound, "length", {value: fn.length});
    Object.defineProperty(bound, "asyncResource", {value: this});
    return bound;
  }
  runInAsyncScope(fn, receiver, ...args) {
    if (typeof fn !== "function") throw invalid("callback must be a function");
    return scope(this.#scope, () => {
      emit("before", this.#id);
      try { return Reflect.apply(fn, receiver, args); }
      finally { emit("after", this.#id); }
    }, undefined, []);
  }
  emitDestroy() {
    if (!this.#destroyed) {
      this.#destroyed = true;
      emit("destroy", this.#id);
    }
    return this;
  }
  asyncId() { return this.#id; }
  triggerAsyncId() { return this.#trigger; }
}
module.exports = {
  AsyncLocalStorage, AsyncResource, createHook, executionAsyncId, executionAsyncResource,
  triggerAsyncId, bind, snapshot, scope,
};
