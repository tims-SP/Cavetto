globalThis.global=globalThis;globalThis.process=require('./pure-process.cjs');globalThis.Buffer=require('buffer').Buffer;
const abort=require('abort-controller');globalThis.AbortController=abort.AbortController;globalThis.AbortSignal=abort.AbortSignal;
const {EventEmitter}=require('events'),{Readable,Writable,Transform}=require('stream'),{pipeline}=require('stream/promises');
const zlib=require('./zlib.cjs');
const globals=require('./host-globals.cjs');globals.installEncoding();const crypto=require('./crypto.cjs');globals.installCrypto(crypto);
const {AsyncLocalStorage}=require('./async-hooks.cjs'),jose=require('jose'),{AsyncLocalStorageContextManager}=require('@opentelemetry/context-async-hooks'),otel=require('@opentelemetry/api');
require('./encoding-smoke.cjs');
const check=(v,m)=>{if(!v)throw Error(m)};
(async()=>{const start=Date.now();let seen=0;let ee=new EventEmitter();ee.once('x',()=>seen++);ee.emit('x');ee.emit('x');check(seen===1,'events');
 const a=new ArrayBuffer(8),v=Buffer.from(a);v[1]=99;check(new Uint8Array(a)[1]===99,'Buffer alias');
 let bytes=0,destroyed=0;const source=Readable.from(Array.from({length:1000},()=>Buffer.alloc(1024,1)));
 const t=new Transform({transform(c,e,cb){cb(null,c)},destroy(e,cb){destroyed++;cb(e)}});
 await pipeline(source,t,new Writable({highWaterMark:1024,write(c,e,cb){bytes+=c.length;queueMicrotask(cb)}}));check(bytes===1024000&&destroyed===1,'stream pipeline');
 const input=Buffer.alloc(1024000,23),compressed=zlib.gzipSync(input),back=zlib.gunzipSync(compressed);check(back.equals(input),'zlib roundtrip');
 let boundedBytes=0,failed=false;
 try{await pipeline(Readable.from([compressed]),zlib.createGunzip({maxOutputLength:65536}),new Writable({write(c,e,cb){boundedBytes+=c.length;cb()}}));}catch(e){failed=e.code==='ERR_BUFFER_TOO_LARGE'}
 check(failed&&boundedBytes<=65536,'codec output budget');
 check(typeof __cavettoNodeControl==='undefined'&&typeof __cavettoNodeCrypto==='undefined'&&typeof __cavettoAsyncSwap==='undefined','raw host unavailable');
 // Real Rust-backed crypto in the same SpiderMonkey WASI Worker. No
 // browser-JS crypto substitution except WASI random_get host entropy.
 const cryptoStart=Date.now();
 check(crypto.createHash('sha256').update('abc').digest('hex')==='ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad','native hash');
 check(crypto.pbkdf2Sync('password','salt',2,32,'sha256').toString('hex')==='ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43','native PBKDF2');
 const secret=Buffer.alloc(32,7);const jwt=await new jose.SignJWT({sub:'wasi'}).setProtectedHeader({alg:'HS256'}).sign(secret);check((await jose.jwtVerify(jwt,secret)).payload.sub==='wasi','JOSE HMAC');
 const jwe=await new jose.CompactEncrypt(Buffer.from('wasi payload')).setProtectedHeader({alg:'dir',enc:'A256GCM'}).encrypt(secret);check(Buffer.from((await jose.compactDecrypt(jwe,secret)).plaintext).toString()==='wasi payload','JOSE AES-GCM');
 let bad=jwe.split('.');bad[4]=(bad[4][0]==='A'?'B':'A')+bad[4].slice(1);let rejected=false;try{await jose.compactDecrypt(bad.join('.'),secret)}catch{rejected=true}check(rejected,'authentication failure');
 const r7=await require("./r7-asym-workload.cjs")(crypto,jose);
 const r81=await require("./r81-cipher-workload.cjs")(crypto,jose,undefined,true);
 const crypto_ms=Date.now()-cryptoStart,contextStart=Date.now();
 check(require('./async-hooks.cjs').scope===undefined&&require('./async-hooks.cjs').snapshot===undefined,'private context snapshots');
 const als=new AsyncLocalStorage(),mgr=new AsyncLocalStorageContextManager().enable(),contextKey=otel.createContextKey('web-r6');
 let release;const pending=new Promise(r=>release=r);
 const stores=Array.from({length:1000},(_,i)=>als.run(i,()=>mgr.with(otel.ROOT_CONTEXT.setValue(contextKey,i),async()=>{await pending;await Promise.resolve();await {then(r){r()}};check(als.getStore()===i&&mgr.active().getValue(contextKey)===i,'WASI ALS isolation');return i})));
 release();check((await Promise.all(stores)).length===1000&&als.getStore()===undefined,'WASI ALS complete');mgr.disable();

 cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify({status:'PASS',bytes,compressed_bytes:compressed.length,codec_budget:true,r81_cipher:r81,r7_asym:r7,r6_crypto:true,r6_contexts:1000,crypto_ms,context_ms:Date.now()-contextStart,crypto_provider:'shared Rust ring/RustCrypto',background_crypto_workers:false,elapsed_ms:Date.now()-start,transport:'unsupported on Web'})],['insert',1,2,null]]));
})().catch(e=>{throw e});
