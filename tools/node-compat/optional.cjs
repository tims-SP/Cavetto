// Explicitly limited Node surfaces needed at import-time by audited drivers.
// No filesystem/network fallback or fake success for unsupported I/O.
const {EventEmitter}=require('events');
const unsupported=()=>{const e=Error('ENOTSUP: capability not installed');e.code='ENOTSUP';throw e};
const channels=new Map();function channel(name){if(!channels.has(name)){const e=new EventEmitter();channels.set(name,{get hasSubscribers(){return e.listenerCount('data')>0},publish(v){e.emit('data',v,name)},subscribe(f){e.on('data',f)},unsubscribe(f){e.off('data',f)}})}return channels.get(name)}
const diagnostics={channel,hasSubscribers:n=>channel(n).hasSubscribers,subscribe:(n,f)=>channel(n).subscribe(f),unsubscribe:(n,f)=>channel(n).unsubscribe(f),tracingChannel(n){return {start:channel(n+':start'),end:channel(n+':end'),asyncStart:channel(n+':asyncStart'),asyncEnd:channel(n+':asyncEnd'),error:channel(n+':error'),get hasSubscribers(){return false},traceSync:f=>f(),tracePromise:f=>f(),traceCallback:f=>f()}}};
module.exports={os:{homedir:()=>'/app',hostname:()=> 'cavetto',platform:()=> 'cavetto',EOL:'\n'},diagnostics,async_hooks:{AsyncResource:class{static bind(fn){return (...args)=>fn(...args)}runInAsyncScope(fn,obj,...args){return fn.apply(obj,args)}}},unsupported};
