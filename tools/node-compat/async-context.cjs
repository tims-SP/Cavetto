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
 constructor(options){this.#default=options?.defaultValue;Object.defineProperty(this,'name',{value:options?.name??''})}
 getStore(){const m=snapshot();return m.has(this)?m.get(this):this.#default}
 enterWith(store){const m=new Map(snapshot());m.set(this,store);swap(m)}
 #restore(had,old){const m=new Map(snapshot());if(had)m.set(this,old);else m.delete(this);swap(m)}
 run(store,fn,...args){if(typeof fn!=='function')throw Object.assign(TypeError('callback'),{code:'ERR_INVALID_ARG_TYPE'});const prev=snapshot(),had=prev.has(this),old=prev.get(this);this.enterWith(store);try{return fn(...args)}finally{this.#restore(had,old)}}
 exit(fn,...args){const prev=snapshot(),had=prev.has(this),old=prev.get(this);this.disable();try{return fn(...args)}finally{this.#restore(had,old)}}
 disable(){const m=new Map(snapshot());m.delete(this);swap(m)}
 withScope(store){const prev=snapshot(),had=prev.has(this),old=prev.get(this);this.enterWith(store);let disposed=false;const dispose=()=>{if(!disposed){disposed=true;this.#restore(had,old)}};return {dispose,[Symbol.dispose]:dispose}}
 static bind(fn){return bind(fn)}
 static snapshot(){const s=snapshot();return (fn,...args)=>scope(s,fn,undefined,args)}
}
let next=1;
class AsyncResource{
 #scope=snapshot();#id=next++;
 constructor(type){if(typeof type!=='string'||!type)throw TypeError('type required')}
 static bind(fn,type,receiver){return new this(type||fn.name||'bound-anonymous-fn').bind(fn,receiver)}
 bind(fn,receiver){const resource=this;return function(...args){return resource.runInAsyncScope(fn,receiver===undefined?this:receiver,...args)}}
 runInAsyncScope(fn,receiver,...args){return scope(this.#scope,fn,receiver,args)}
 emitDestroy(){return this}
 asyncId(){return this.#id}
}
function unsupported(){throw Object.assign(Error('ENOTSUP: async_hooks lifecycle instrumentation not installed'),{code:'ENOTSUP'})}
module.exports={AsyncLocalStorage,AsyncResource,createHook:unsupported,bind,snapshot,scope};
