const {rpc}=require('./bridge.cjs');
const p={env:rpc('env'),argv:['cavetto'],platform:'cavetto',version:'v24.0.0',versions:{node:'24.0.0'},browser:false,
 nextTick:(fn,...args)=>queueMicrotask(()=>fn(...args)),cwd:()=>'/',
 hrtime(prev){const n=Math.floor(rpc('now')*1e6);let sec=Math.floor(n/1e9),ns=n%1e9;if(prev){sec-=prev[0];ns-=prev[1];if(ns<0){ns+=1e9;sec--}}return [sec,ns]},
 emitWarning:(msg)=>console.warn(String(msg)),on(){return this},once(){return this},off(){return this},removeListener(){return this}
};p.hrtime.bigint=()=>BigInt(Math.floor(rpc('now')*1e6));module.exports=p;
