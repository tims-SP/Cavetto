// Real native Promise job capture/restoration; no Promise monkey patch.
// Resource snapshots share an ALS frame until a storage transition.
// Capture the runtime queue before the Node globals are installed. Internal
// continuations such as Web nextTick already have their own async resource.
const enqueueMicrotask = globalThis.queueMicrotask;
const swap=globalThis.__cavettoAsyncSwap;
delete globalThis.__cavettoAsyncSwap;
if(typeof swap!=='function')throw Error('Missing native async context provider');
const storageFrame=Symbol('storageFrame');
swap(new Map());
const snapshot=()=>swap();
function setStorageFrame(frame){const s=new Map(snapshot());s.set(storageFrame,frame);swap(s)}
function scope(s,fn,receiver,args){const old=swap(s);try{return Reflect.apply(fn,receiver,args)}finally{swap(old)}}
function bind(fn,receiver){if(typeof fn!=='function')throw Object.assign(TypeError('callback must be a function'),{code:'ERR_INVALID_ARG_TYPE'});const s=snapshot();return function(...args){return scope(s,fn,receiver===undefined?this:receiver,args)}}
class AsyncLocalStorage{
 #default;
 #name;
 constructor(options = Object.create(null)) {
   if (options === null || Array.isArray(options) || typeof options !== 'object') {
     throw invalid('The "options" argument must be of type object. Received ' +
       require('./argument-errors.ts').received(options));
   }
   this.#default=options.defaultValue;
   this.#name=options.name===undefined?'':`${options.name}`;
 }
 get name(){return this.#name}
 getStore(){const m=snapshot().get(storageFrame);return m?.has(this)?m.get(this):this.#default}
 enterWith(store){const m=new Map(snapshot().get(storageFrame));m.set(this,store);setStorageFrame(m)}
 #restore(had,old){
   this.enterWith(old);
   if(had||!Object.is(old,this.#default))return;
   const frame=snapshot().get(storageFrame);
   if(!frame?.has(this)||!Object.is(frame.get(this),old))return;
   const m=new Map(frame);m.delete(this);setStorageFrame(m);
 }
 run(store,fn,...args){
   const old=this.getStore();
   if(Object.is(old,store))return Reflect.apply(fn,null,args);
   const had=snapshot().get(storageFrame)?.has(this)??false;
   this.enterWith(store);
   try{return Reflect.apply(fn,null,args)}finally{this.#restore(had,old)}
 }
 exit(fn,...args){return this.run(undefined,fn,...args)}
 disable(){snapshot().get(storageFrame)?.delete(this)}
 withScope(store){
   const old=this.getStore();
   const had=snapshot().get(storageFrame)?.has(this)??false;
   this.enterWith(store);
   let disposed=false;
   const dispose=()=>{
     if(disposed)return;
     disposed=true;
     this.#restore(had,old);
   };
   return {dispose,[Symbol.dispose](){this.dispose()}};
 }
 static bind(fn){return AsyncResource.bind(fn)}
 static snapshot(){return AsyncLocalStorage.bind((fn,...args)=>fn(...args))}
}
// Only resources explicitly created by the adapter participate in hook events.
// Promise context itself is carried by SpiderMonkey's native job queue.
const currentResource = Symbol("executionResource");
const root = {};
let next = 2;
let hooks = new Set();
let pendingHooks;
let emitting = 0;
const hookCallbacks = new WeakMap();
function invalid(message) {
  return Object.assign(new TypeError(message), {code: "ERR_INVALID_ARG_TYPE"});
}
function editableHooks() {
  if (emitting === 0) return hooks;
  return pendingHooks ??= new Set(hooks);
}
class AsyncHook {
  constructor(callbacks) {
    const {init, before, after, destroy, promiseResolve, trackPromises} = callbacks;
    const registered = {init, before, after, destroy, promiseResolve};
    for (const key of ["init", "before", "after", "destroy", "promiseResolve"]) {
      const callback = registered[key];
      if (callback !== undefined && typeof callback !== "function") {
        throw Object.assign(new TypeError("hook." + key + " must be a function"), {code: "ERR_ASYNC_CALLBACK"});
      }
    }
    if (trackPromises !== undefined && typeof trackPromises !== "boolean") {
      throw invalid("trackPromises must be a boolean");
    }
    if (trackPromises === false && promiseResolve !== undefined) {
      throw Object.assign(new TypeError("trackPromises must not be false when promiseResolve is enabled"), {code: "ERR_INVALID_ARG_VALUE"});
    }
    hookCallbacks.set(this, registered);
  }
  enable() {
    const registered = hookCallbacks.get(this);
    if (registered && (registered.init || registered.before || registered.after || registered.destroy || registered.promiseResolve)) {
      editableHooks().add(this);
    }
    return this;
  }
  disable() {
    editableHooks().delete(this);
    return this;
  }
}
function createHook(callbacks) {
  return new AsyncHook(callbacks);
}
function hasInitHook() {
  for (const hook of hooks) {
    if (hookCallbacks.get(hook).init !== undefined) return true;
  }
  return false;
}
function emit(key, ...args) {
  emitting++;
  try {
    for (const hook of hooks) {
      const callback = hookCallbacks.get(hook)[key];
      if (callback !== undefined) Reflect.apply(callback, hook, args);
    }
  } finally {
    if (--emitting === 0 && pendingHooks !== undefined) {
      hooks = pendingHooks;
      pendingHooks = undefined;
    }
  }
}
function executionAsyncResource() { return snapshot().get(currentResource) ?? root; }
let executionAsyncId;
let triggerAsyncId;

const destroyRegistry = new FinalizationRegistry(id => emit("destroy", id));
function hasDestroyHook() {
  for (const hook of hooks) {
    if (hookCallbacks.get(hook).destroy !== undefined) return true;
  }
  return false;
}

class AsyncResource {
  #scope;
  #id;
  #trigger;
  #destroyed = false;
  static {
    executionAsyncId = function executionAsyncId() {
      const current = snapshot().get(currentResource);
      return current == null ? 1 : current.#id;
    };
    triggerAsyncId = function triggerAsyncId() {
      const current = snapshot().get(currentResource);
      return current == null ? 0 : current.#trigger;
    };
  }
  constructor(type, options = Object.create(null)) {
    if (typeof type !== "string") throw invalid("type must be a string");
    let requireManualDestroy = false;
    if (typeof options === "number") {
      this.#trigger = options;
    } else {
      this.#trigger = options.triggerAsyncId === undefined ? executionAsyncId() : options.triggerAsyncId;
      requireManualDestroy = !!options.requireManualDestroy;
    }
    if (!Number.isSafeInteger(this.#trigger) || this.#trigger < -1) {
      throw Object.assign(new RangeError("invalid triggerAsyncId"), {code: "ERR_INVALID_ASYNC_ID"});
    }
    this.#scope = new Map(snapshot());
    this.#id = next++;
    this.#scope.set(currentResource, this);
    if (hasInitHook()) {
      if (type === "") {
        throw Object.assign(new TypeError("type must not be empty"), {code: "ERR_ASYNC_TYPE"});
      }
      emit("init", this.#id, type, this.#trigger, this);
    }
    if (!requireManualDestroy && !this.#destroyed && hasDestroyHook()) {
      destroyRegistry.register(this, this.#id, this);
    }
  }
  static bind(fn, type, receiver) {
    return new AsyncResource(type || fn.name || "bound-anonymous-fn").bind(fn, receiver);
  }
  bind(fn, receiver) {
    if (typeof fn !== "function") throw invalid("fn must be a function");
    const resource = this;
    let bound;
    if (receiver === undefined) {
      bound = function(...args) {
        return resource.runInAsyncScope(fn, this, ...args);
      };
    } else {
      bound = Reflect.apply(Function.prototype.bind, resource.runInAsyncScope, [resource, fn, receiver]);
    }
    const {deprecate} = require("./util-functions.ts");
    const message = "The asyncResource property on bound functions is deprecated";
    let exposedResource = resource;
    Object.defineProperties(bound, {
      length: {
        __proto__: null,
        value: fn.length, configurable: true, enumerable: false, writable: false,
      },
      asyncResource: {
        __proto__: null,
        configurable: true,
        enumerable: true,
        get: deprecate(function() { return exposedResource; }, message, "DEP0172", {modifyPrototype: false}),
        set: deprecate(function(value) { exposedResource = value; }, message, "DEP0172", {modifyPrototype: false}),
      },
    });
    return bound;
  }
  runInAsyncScope(fn, receiver, ...args) {
    const caller = snapshot();
    const active = new Map(caller);
    active.set(currentResource, this);
    swap(active);
    try {
      emit("before", this.#id);
      try { return scope(this.#scope, fn, receiver, args); }
      finally { emit("after", this.#id); }
    } finally {
      const restored = new Map(snapshot());
      if (caller.has(currentResource)) restored.set(currentResource, caller.get(currentResource));
      else restored.delete(currentResource);
      swap(restored);
    }
  }
  emitDestroy() {
    if (this.#destroyed) return this;
    this.#destroyed = true;
    destroyRegistry.unregister(this);
    emit("destroy", this.#id);
    return this;
  }
  asyncId() { return this.#id; }
  triggerAsyncId() { return this.#trigger; }
}
// The bootstrap owns the single Promise job and the exception checkpoint.
// Attach lifecycle events to that same job, including on callback failure.
function enqueueWithResource(type, callback, args = [], enqueue = enqueueMicrotask) {
  const resource = new AsyncResource(type, {__proto__: null, requireManualDestroy: true});
  resource.callback = callback;
  try {
    enqueue(() => {
      try { resource.runInAsyncScope(resource.callback, undefined, ...args); }
      finally { resource.emitDestroy(); }
    });
  } catch (error) {
    resource.emitDestroy();
    throw error;
  }
}
function queueMicrotask(callback) {
  if (typeof callback !== "function") {
    throw invalid('The "callback" argument must be of type function. Received ' +
      require("./argument-errors.ts").received(callback));
  }
  if (!hooks.size) {
    // A resource alone is not an active storage frame.
    const frame = snapshot().get(storageFrame);
    if (!frame?.size) {
      return enqueueMicrotask(callback);
    }
  }
  enqueueWithResource("Microtask", callback);
}
module.exports = {
  AsyncLocalStorage, AsyncResource, createHook, executionAsyncId, executionAsyncResource,
  triggerAsyncId, bind, snapshot, scope, enqueueMicrotask, enqueueWithResource, queueMicrotask,
};
