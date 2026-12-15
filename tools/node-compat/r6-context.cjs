const assert=require('assert'),{AsyncLocalStorage,AsyncResource}=require('async_hooks'),{AsyncLocalStorageContextManager}=require('@opentelemetry/context-async-hooks'),api=require('@opentelemetry/api');
const core=typeof cavettoEmit==='function';
if(core)cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
const status=v=>{if(core)cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));else{console.log(JSON.stringify(v));if(v.status!=='PASS')process.exitCode=1}};
async function main(){
 assert.strictEqual(require('async_hooks').scope,undefined);assert.strictEqual(require('async_hooks').snapshot,undefined);
 const als=new AsyncLocalStorage(),other=new AsyncLocalStorage(),trace=new AsyncLocalStorageContextManager().enable();
 const key=api.createContextKey('r6'),n=1000;
 let resolve;const pending=new Promise(r=>resolve=r);
 const jobs=Array.from({length:n},(_,i)=>als.run(i,()=>other.run('nested:'+i,()=>trace.with(api.ROOT_CONTEXT.setValue(key,i),async()=>{
   assert.strictEqual(als.getStore(),i);
   await pending;assert.strictEqual(als.getStore(),i);assert.strictEqual(other.getStore(),'nested:'+i);assert.strictEqual(trace.active().getValue(key),i);
   await Promise.resolve(1);assert.strictEqual(als.getStore(),i);
   await {then(r){assert.strictEqual(als.getStore(),i);r(2)}};assert.strictEqual(als.getStore(),i);
   if(i<16){await new Promise((r,j)=>setTimeout(()=>{try{assert.strictEqual(als.getStore(),i);r()}catch(e){j(e)}},1));assert.strictEqual(als.getStore(),i);}
   return i;
 }))));
 assert.strictEqual(als.getStore(),undefined);
 if(core){await new Promise(resolve=>{globalThis.__cavettoReceive=()=>{resolve();return JSON.stringify({accepted:true})};status({status:'READY_GC'})})}
 als.run('resolver',()=>resolve());assert.strictEqual(als.getStore(),undefined);
 const values=await Promise.all(jobs);assert.strictEqual(values.length,n);
 const v=als.run('captured',()=>new AsyncResource('test'));assert.strictEqual(v.runInAsyncScope(()=>als.getStore()),'captured');
 const snap=als.run('snapshot',()=>AsyncLocalStorage.snapshot());assert.strictEqual(snap(()=>als.getStore()),'snapshot');assert.strictEqual(als.getStore(),undefined);
 assert.throws(()=>als.run('throw',()=>{throw Error('expected')}));assert.strictEqual(als.getStore(),undefined);
 let release;const abandoned=new Promise(r=>release=r);
 const disabled=als.run('old',async()=>{await abandoned;assert.strictEqual(als.getStore(),'old')});
 als.disable();release();await disabled;
 const wasmBytes=new Uint8Array([0,97,115,109,1,0,0,0]);const wasm=typeof WebAssembly!=='undefined'&&WebAssembly.validate(wasmBytes);let wasmCspBlocked=false;if(wasm)await als.run('wasm',async()=>{try{await WebAssembly.compile(wasmBytes)}catch(e){if(!(e instanceof WebAssembly.CompileError&&/CSP/i.test(String(e))))throw e;wasmCspBlocked=true}assert.strictEqual(als.getStore(),'wasm')});
 if(typeof Atomics!=='undefined'&&typeof Atomics.waitAsync==='function'&&typeof SharedArrayBuffer==='function'){await als.run('atomics',async()=>{const a=new Int32Array(new SharedArrayBuffer(4));const r=Atomics.waitAsync(a,0,0,5);assert.strictEqual(await r.value,'timed-out');assert.strictEqual(als.getStore(),'atomics')})}
 trace.disable();
 return {status:'PASS',concurrentContexts:n,package:'@opentelemetry/context-async-hooks',pending:true,settled:true,thenable:true,timers:true,disable:true,wasm,wasmCspBlocked};
}
main().then(status,e=>status({status:'FAIL',error:String(e),stack:e.stack}));
