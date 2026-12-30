// Spec: docs/specs/node-compat.md. Share the npm listener implementation with
// streams. The public constructor also supports per-instance Promise capture.
const Base=require('./node_modules/events/events.js');
const capture=Symbol('kCapture');
const rejection=Symbol.for('nodejs.rejection');
const monitor=Symbol('events.errorMonitor');
function checked(name,value){
 if(typeof value!=='boolean'){
  const {received}=require('./argument-errors.ts');
  throw Object.assign(TypeError('The "'+name+'" property must be of type boolean. Received '+received(value)),{code:'ERR_INVALID_ARG_TYPE'});
 }
 return value;
}
function EventEmitter(options){ EventEmitter.init.call(this,options) }
function listenerCount(type,listener){
 const events=this._events;
 if(events!==undefined){
  const evlistener=events[type];
  if(typeof evlistener==='function'){
   if(listener!=null)return listener===evlistener||listener===evlistener.listener?1:0;
   return 1;
  }
  if(evlistener!==undefined){
   if(listener!=null){
    let matching=0;
    for(let i=0;i<evlistener.length;i++){
     if(evlistener[i]===listener||evlistener[i].listener===listener)matching++;
    }
    return matching;
   }
   return evlistener.length;
  }
 }
 return 0;
}
Object.defineProperty(EventEmitter,'name',{value:'EventEmitter',configurable:true});
Object.setPrototypeOf(EventEmitter,Base);
EventEmitter.prototype=Object.create(Object.getPrototypeOf(Base.prototype),Object.getOwnPropertyDescriptors(Base.prototype));
EventEmitter.prototype.constructor=EventEmitter;
EventEmitter.prototype.listenerCount=listenerCount;
const {validateMaxListeners}=require('./listener-limit.ts');
EventEmitter.prototype.setMaxListeners=function setMaxListeners(value){
 validateMaxListeners(value);
 this._maxListeners=value;
 return this;
};
// The bundled emitter writes warnings directly to console. Keep its once
// wrappers and removal machinery, but deliver structured process warnings.
function validateListener(listener){
 if(typeof listener!=='function'){
  const {received}=require('./argument-errors.ts');
  throw Object.assign(TypeError('The "listener" argument must be of type function. Received '+received(listener)),{code:'ERR_INVALID_ARG_TYPE'});
 }
}
for(const method of ['once','prependOnceListener','removeListener']){
 const base=Base.prototype[method];
 EventEmitter.prototype[method]=function(type,listener){
  validateListener(listener);
  return base.call(this,type,listener);
 };
 Object.defineProperty(EventEmitter.prototype[method],'name',{value:method,configurable:true});
}
EventEmitter.prototype.off=EventEmitter.prototype.removeListener;
EventEmitter.prototype.removeAllListeners=function removeAllListeners(type){
 const events=this._events;
 if(arguments.length || !events?.removeListener){
  return Base.prototype.removeAllListeners.apply(this,arguments);
 }
 // The base package only visits string keys. Notify observers for symbols
 // in insertion order too, keeping the removal observers until last.
 for(const key of Reflect.ownKeys(events)){
  if(key!=='removeListener')this.removeAllListeners(key);
 }
 this.removeAllListeners('removeListener');
 this._events=Object.create(null);
 this._eventsCount=0;
 return this;
};
function register(target,type,listener,prepend){
 validateListener(listener);
 if(target._events===undefined){
  target._events=Object.create(null);
  target._eventsCount=0;
 }
 let events=target._events;
 if(events.newListener!==undefined){
  target.emit('newListener',type,listener.listener??listener);
  events=target._events;
 }
 let list=events[type];
 if(list===undefined){events[type]=listener;++target._eventsCount}
 else{
  if(typeof list==='function')list=events[type]=prepend?[listener,list]:[list,listener];
  else if(prepend)list.unshift(listener);
  else list.push(listener);
  const limit=Base.prototype.getMaxListeners.call(target);
  if(list.length>limit&&limit>0&&!list.warned){
   list.warned=true;
   if(typeof process!=='undefined' && typeof process.emitWarning==='function'){
    const label=target.constructor?.name||'EventEmitter';
    const warning=new Error('Possible EventEmitter memory leak detected. '+list.length+' '+String(type)+
     ' listeners added to ['+label+']. MaxListeners is '+limit+'. Use emitter.setMaxListeners() to increase limit');
    process.emitWarning(Object.assign(warning,{
     name:'MaxListenersExceededWarning',emitter:target,type,count:list.length,
    }));
   }
  }
 }
 return target;
}
EventEmitter.prototype.addListener=function addListener(type,listener){return register(this,type,listener,false)};
EventEmitter.prototype.on=EventEmitter.prototype.addListener;
EventEmitter.prototype.prependListener=function prependListener(type,listener){return register(this,type,listener,true)};
Object.assign(EventEmitter,{EventEmitter,listenerCount:Base.listenerCount,once:Base.once,usingDomains:false,
 captureRejectionSymbol:rejection,errorMonitor:monitor,kMaxEventTargetListeners:Symbol('events.maxEventTargetListeners'),
 kMaxEventTargetListenersWarned:Symbol('events.maxEventTargetListenersWarned')});
EventEmitter.prototype[capture]=false;
Object.defineProperties(EventEmitter,{
 defaultMaxListeners:{
  enumerable:true,
  get:()=>Base.defaultMaxListeners,
  set(value){
   validateMaxListeners(value,'defaultMaxListeners');
   Base.defaultMaxListeners=value;
  }
 },
 captureRejections:{enumerable:true,get:()=>EventEmitter.prototype[capture],set:value=>{
  EventEmitter.prototype[capture]=checked('EventEmitter.captureRejections',value);
 }}
});
EventEmitter.init=function(options){
 Base.init.call(this);
 if(options?.captureRejections){
  checked('options.captureRejections',options.captureRejections);
  this[capture]=!!options.captureRejections;
 }else{
  this[capture]=EventEmitter.prototype[capture];
 }
};
function onRejection(ee,reason,name,args){
 if(typeof ee[rejection]==='function'){ee[rejection](reason,name,...args);return}
 const previous=ee[capture];
 ee[capture]=false;
 try{ee.emit('error',reason)}finally{ee[capture]=previous}
}
EventEmitter.prototype.emit=function emit(name,...args){
 if(name==='error'&&listenerCount.call(this,monitor)>0)this.emit(monitor,...args);
 if(name==='error'&&!listenerCount.call(this,name)){
  const context=args[0];
  if(context instanceof Error)throw context;
  const {inspectValue}=require('./util-format.ts');
  let inspected;
  try{inspected=inspectValue(context)}catch{inspected=String(context)}
  throw Object.assign(new Error('Unhandled error. ('+inspected+')'),{code:'ERR_UNHANDLED_ERROR',context});
 }
 if(!this[capture]||!listenerCount.call(this,name))return Base.prototype.emit.call(this,name,...args);
 for(const listener of Base.prototype.rawListeners.call(this,name)){
  const result=Reflect.apply(listener,this,args);
  if(result==null)continue;
  try{
   const then=result.then;
   if(typeof then==='function')then.call(result,undefined,reason=>process.nextTick(onRejection,this,reason,name,args));
  }catch(e){this.emit('error',e)}
 }
 return true;
};
module.exports=EventEmitter;
