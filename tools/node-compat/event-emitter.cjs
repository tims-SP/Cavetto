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
Object.setPrototypeOf(EventEmitter,Base);
EventEmitter.prototype=Object.create(Object.getPrototypeOf(Base.prototype),Object.getOwnPropertyDescriptors(Base.prototype));
EventEmitter.prototype.constructor=EventEmitter;
EventEmitter.prototype.listenerCount=listenerCount;
Object.assign(EventEmitter,{EventEmitter,listenerCount:Base.listenerCount,once:Base.once,usingDomains:false,
 captureRejectionSymbol:rejection,errorMonitor:monitor,kMaxEventTargetListeners:Symbol('events.maxEventTargetListeners'),
 kMaxEventTargetListenersWarned:Symbol('events.maxEventTargetListenersWarned')});
EventEmitter.prototype[capture]=false;
Object.defineProperties(EventEmitter,{
 defaultMaxListeners:Object.getOwnPropertyDescriptor(Base,'defaultMaxListeners'),
 captureRejections:{enumerable:true,get:()=>EventEmitter.prototype[capture],set:value=>{
  EventEmitter.prototype[capture]=checked('EventEmitter.captureRejections',value);
 }}
});
EventEmitter.init=function(options){
 Base.init.call(this);
 this[capture]=options?.captureRejections==null?EventEmitter.captureRejections:
  checked('options.captureRejections',options.captureRejections);
};
function onRejection(ee,reason,name,args){
 if(typeof ee[rejection]==='function'){ee[rejection](reason,name,...args);return}
 const previous=ee[capture];
 ee[capture]=false;
 try{ee.emit('error',reason)}finally{ee[capture]=previous}
}
EventEmitter.prototype.emit=function(name,...args){
 if(name==='error'&&this.listenerCount(monitor)>0)this.emit(monitor,...args);
 if(!this[capture]||!this.listenerCount(name))return Base.prototype.emit.call(this,name,...args);
 for(const listener of this.rawListeners(name)){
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
