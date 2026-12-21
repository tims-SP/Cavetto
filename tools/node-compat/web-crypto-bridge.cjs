// WASI Worker has no ambient native reactor. Reuse Rust crypto and the exact
// typed-array bridge, but defer Promise settlement to a microtask in this
// Worker. Heavy crypto cannot be concurrently offloaded on this target.
const native=globalThis.__cavettoNodeCrypto;
delete globalThis.__cavettoNodeCrypto;
if(typeof native!=='function')throw Error('Web native Crypto provider unavailable');
const zero=new Uint8Array();
function call(meta,a=zero,b=zero,c=zero,d=zero){
 const r=native(JSON.stringify(meta),a,b,c,d);
 if(r instanceof Uint8Array)return r;
 if(r.error)throw Object.assign(Error(r.error),{code:/^([A-Z0-9_]+):/.exec(r.error)?.[1]||'EIO'});
 return r.ok;
}
const cryptoSync=(op,args=[],a,b,c,d)=>call({op,args},a,b,c,d);
// Computation happens at submission so later caller mutations cannot change
// the bytes. Only callbacks/Promise reactions are deferred in the Worker.
function settle(meta,a,b,c,d){
 if(typeof __CAVETTO_CHILD__!=="undefined"&&__CAVETTO_CHILD__){
   // Snapshot inputs at submission. An explicit exit can cancel queued work
   // before the child reaches its next microtask checkpoint.
   const {hasExited}=require("./worker-exit.ts");
   const snapshot=[a,b,c,d].map(input=>input===undefined?zero:new Uint8Array(input));
   return Promise.resolve().then(()=>hasExited()?new Promise(()=>{}):call(meta,...snapshot));
 }
 try{return Promise.resolve(call(meta,a,b,c,d))}catch(e){return Promise.reject(e)}
}
const cryptoAsync=(op,args=[],a,b,c,d)=>settle({op,args},a,b,c,d);
const cryptoKeyAsync=(key,usage,op,args=[],a,b,c,d,derive=null)=>settle({op,args,key,usage,derive},a,b,c,d);
module.exports={cryptoSync,cryptoAsync,cryptoKeyAsync};
