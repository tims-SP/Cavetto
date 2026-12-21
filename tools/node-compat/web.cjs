const {EventEmitter}=require('events'),{Readable,Writable,Transform}=require('stream'),{pipeline}=require('stream/promises');
const zlib=require('node:zlib');
const crypto=require('node:crypto');
const {AsyncLocalStorage}=require('node:async_hooks'),jose=require('jose'),{AsyncLocalStorageContextManager}=require('@opentelemetry/context-async-hooks'),otel=require('@opentelemetry/api');
require('./encoding-smoke.cjs');
const check=(v,m)=>{if(!v)throw Error(m)};
{
  const {addAbortListener} = require("node:events");
  const qs = require("node:querystring");
  const ac = new AbortController();
  let calls = 0, original, second;
  ac.signal.addEventListener('abort', e => { original = e; e.stopImmediatePropagation(); });
  const disposable = addAbortListener(ac.signal, e => { calls++; second = e; });
  ac.abort();
  check(original?.target === ac.signal && original === second && calls === 1, "addAbortListener target");
  disposable[Symbol.dispose]();
  check(qs.parse("aaab=cc","aab","=").aaab === "cc", "querystring partial delimiter");
  check(qs.parse("a+b=c+d",undefined,undefined,{decodeURIComponent:s=>s})["a%20b"]==="c%20d", "querystring decode");
}
{
  const {PassThrough} = require('node:stream');
  const {createInterface} = require('node:readline');
  const {stripVTControlCharacters} = require('node:util');
  const input = new PassThrough();
  const rl = createInterface({input, terminal: true});
  const lines = [];
  rl.on('history', h => lines.push('history ' + h[0]));
  rl.on('line', line => lines.push('line ' + line));
  rl.write('ac');
  rl.write(null, {name: 'left'});
  rl.write('b');
  rl.write('\n');
  check(JSON.stringify(rl.history) === '["abc"]', 'readline history');
  check(lines.join('|') === 'history abc|line abc', 'readline history before line');
  rl.close();
  check(stripVTControlCharacters('\u001ba') === '\u001ba', 'stripVTControlCharacters preserves ESC a');
}
check(require("node:module").isBuiltin("crypto") && !require("module").isBuiltin("fs"), "WASI module limits");
const loader=require("node:module");
const webRequire=loader.createRequire("/app/web.cjs");
const handle=loader.registerHooks({
 resolve(id,context,next){return id==="virtual-json"?{url:"app:virtual",format:"json",shortCircuit:true}:next(id,context)},
 load(url,context,next){return url==="app:virtual"?{format:"json",source:'{"ok":true}',shortCircuit:true}:next(url,context)}
});
try{
 check(webRequire("virtual-json").ok&&webRequire("node:path")===require("node:path"),"WASI synchronous module hooks");
} finally {handle.deregister()}
const [site]=require("node:util").getCallSites(1);
check(Object.getPrototypeOf(site)===null&&site.lineNumber>=1&&site.column===site.columnNumber&&typeof site.scriptId==="string","WASI call site");
const handledPromise=Promise.reject(123);
Object.defineProperty(handledPromise,"then",{get(){throw Error("observed then")}});
check(require("node:util").markPromiseAsHandled(handledPromise)===undefined,"WASI handled promise");
check(require("path") === require("node:path"), "WASI alias");
require("./web-esm.mjs").testWebEsmExports();
(async()=>{const start=Date.now();let seen=0;let ee=new EventEmitter();ee.once('x',()=>seen++);ee.emit('x');ee.emit('x');check(seen===1,'events');
 const bytesView = Uint8Array.of(99,97,98,97).subarray(1);
 const copied = Buffer.concat([bytesView],5);
 bytesView.fill(0);
 check(copied.toString("hex")==="6162610000" && copied.lastIndexOf("a")===2 &&
   copied.indexOf("a",1,2)===-1 && copied.includes("b",0,2), "WASI bounded Buffer operations");
 const sentinel=Buffer.from([1,0,0,0,0,4]), sentinelView=sentinel.subarray(1,5);
 sentinelView.writeUInt32BE(0xdeadbeef);
 check(sentinel[0]===1 && sentinel[5]===4 && sentinelView.toString("hex")==="deadbeef", "WASI numeric writer subarray sentinels");
 const frac=Buffer.alloc(8);
 check(frac.writeInt32LE(-5.75,0)===4 && frac.readInt32LE(0)===-5 && frac.writeInt32BE(5,4)===8 && frac.readInt32BE(4)===5, "WASI negative fractional integer");
 const bigEndian=Buffer.alloc(16);
 check(bigEndian.writeBigInt64LE(0x0102030405060708n,0)===8 && bigEndian.readBigInt64LE(0)===0x0102030405060708n && bigEndian.writeBigUInt64BE(0x0102030405060708n,8)===16 && bigEndian.readBigUInt64BE(8)===0x0102030405060708n, "WASI BigInt endian");
 const ieee=Buffer.alloc(8); ieee.writeDoubleLE(-0,0);
 check(ieee.readDoubleLE(0)===0 && Object.is(ieee.readDoubleLE(0),-0) && ieee.toString("hex")==="0000000000000080", "WASI IEEE negative zero");
 const guard=Buffer.alloc(6,0xa5); let badOffset=false;
 try{guard.writeUInt32LE(1,3)}catch(error){badOffset=error.code==="ERR_OUT_OF_RANGE"}
 check(badOffset && guard.toString("hex")==="a5a5a5a5a5a5", "WASI failed offset leaves bytes unchanged");
 const {inherits,callbackify}=require("node:util");
 function Parent() {}
 function Child() {}
 inherits(Child,Parent);
 check(new Child() instanceof Parent && !Object.keys(Child).includes("super_"), "WASI util.inherits");
 const callbackError=await new Promise(resolve=>callbackify(()=>Promise.reject(0))(resolve));
 check(callbackError.code==="ERR_FALSY_VALUE_REJECTION" && callbackError.reason===0, "WASI callbackify");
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
 const argon={message:'1234567890',nonce:'saltsalt',parallelism:1,memory:8,passes:3,tagLength:64};
 const argonExpected='d16ad773b1c6400d3193bc3e66271603e9de72bace20af3f89c236f5434cdec99072ddfc6b9c77ea9f386c0e8d7cb0c37cec6ec3277a22c92d5be58ef67c7eaa';
 const password=await crypto.subtle.importKey('raw-secret',Buffer.from(argon.message),'Argon2d',false,['deriveBits']);
 const tag=await crypto.subtle.deriveBits({...argon,name:'Argon2d',nonce:Buffer.from(argon.nonce)},password,512);
 check(crypto.argon2Sync('argon2d',argon).toString('hex')===argonExpected&&Buffer.from(tag).toString('hex')===argonExpected,'native Argon2d');
 let fipsError;
 try{crypto.setFips(1)}catch(error){fipsError=error.code}
 check(crypto.getFips()===0&&fipsError==="ERR_CRYPTO_FIPS_UNAVAILABLE","WASI provider state");
 let invalidPfx;
 try{crypto.parsePKCS12(Buffer.from("not a bundle"))}catch(error){invalidPfx=error.code}
 check(invalidPfx==="ERR_CRYPTO_OPERATION_FAILED","WASI PKCS#12 validation");
 const prime=crypto.generatePrimeSync(32,{bigint:true,add:12n,rem:11n});
 check(prime%12n===11n&&crypto.checkPrimeSync(prime)&&!crypto.checkPrimeSync(1n),'WASI prime checks');
 for(const variant of ['x25519','ml-kem-768']){
  const {publicKey,privateKey}=crypto.generateKeyPairSync(variant,{});
  const {sharedKey,ciphertext}=crypto.encapsulate(publicKey);
  const opened=await new Promise((resolve,reject)=>crypto.decapsulate(privateKey,ciphertext,(error,key)=>error?reject(error):resolve(key)));
  check(opened.equals(sharedKey),'WASI KEM '+variant);
 }
 const dhPeer=crypto.getDiffieHellman('modp14');
 const dhLocal=crypto.createDiffieHellman(dhPeer.getPrime(),dhPeer.getGenerator());
 const dhPublic=dhLocal.generateKeys('base64');
 const dhOther=dhPeer.generateKeys('hex');
 check(dhPeer.computeSecret(dhPublic,'base64','hex')===dhLocal.computeSecret(dhOther,'hex','hex'),'WASI MODP14 exchange');
 const ecdh=crypto.ECDH('prime256v1');
 const compressedPoint=ecdh.generateKeys('buffer','compressed');
 check(crypto.ECDH.convertKey(compressedPoint,'prime256v1','buffer','hex','hybrid')===ecdh.getPublicKey('hex','hybrid'),'WASI SEC1 conversion');
 const macKey=Buffer.alloc(32,7),customization=Buffer.of(1,2),message=Buffer.from('abc');
 const tagHex='477a53718895b1c91d5bbb4090ab08a59ba08df3990f6410900ac3d3e5f2a345';
 check(crypto.createMac('kmac128',macKey,{outputLength:32,customization}).update(message).final('hex')===tagHex,'WASI KMAC');
 const verifyKey=await crypto.subtle.importKey('raw-secret',macKey,'KMAC128',false,['verify']);
 const algorithm={name:'KMAC128',outputLength:256,customization};
 check(await crypto.subtle.verify(algorithm,verifyKey,Buffer.from(tagHex,'hex'),message),'WASI KMAC verify');
 check(!await crypto.subtle.verify(algorithm,verifyKey,Buffer.from(tagHex,'hex'),Buffer.of(1)),'WASI KMAC wrong data');
 check(crypto.createMac('poly1305',macKey).update('12345678').update('123456789').final('hex')==='44b6b934bd0ce59acd3637e610c6b843','WASI Poly1305');
 const secret=Buffer.alloc(32,7);const jwt=await new jose.SignJWT({sub:'wasi'}).setProtectedHeader({alg:'HS256'}).sign(secret);check((await jose.jwtVerify(jwt,secret)).payload.sub==='wasi','JOSE HMAC');
 const jwe=await new jose.CompactEncrypt(Buffer.from('wasi payload')).setProtectedHeader({alg:'dir',enc:'A256GCM'}).encrypt(secret);check(Buffer.from((await jose.compactDecrypt(jwe,secret)).plaintext).toString()==='wasi payload','JOSE AES-GCM');
 let bad=jwe.split('.');bad[4]=(bad[4][0]==='A'?'B':'A')+bad[4].slice(1);let rejected=false;try{await jose.compactDecrypt(bad.join('.'),secret)}catch{rejected=true}check(rejected,'authentication failure');
 const r7=await require("./r7-asym-workload.cjs")(crypto,jose);
 const r81=await require("./r81-cipher-workload.cjs")(crypto,jose,undefined,true);
 const crypto_ms=Date.now()-cryptoStart,contextStart=Date.now();
 check(require('node:async_hooks').scope===undefined&&require('node:async_hooks').snapshot===undefined,'private context snapshots');
 const als=new AsyncLocalStorage(),mgr=new AsyncLocalStorageContextManager().enable(),contextKey=otel.createContextKey('web-r6');
 let release;const pending=new Promise(r=>release=r);
 const stores=Array.from({length:1000},(_,i)=>als.run(i,()=>mgr.with(otel.ROOT_CONTEXT.setValue(contextKey,i),async()=>{await pending;await Promise.resolve();await {then(r){r()}};check(als.getStore()===i&&mgr.active().getValue(contextKey)===i,'WASI ALS isolation');return i})));
 release();check((await Promise.all(stores)).length===1000&&als.getStore()===undefined,'WASI ALS complete');mgr.disable();

 cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify({status:'PASS',bytes,compressed_bytes:compressed.length,codec_budget:true,r81_cipher:r81,r7_asym:r7,r6_crypto:true,r6_contexts:1000,crypto_ms,context_ms:Date.now()-contextStart,crypto_provider:'shared Rust ring/RustCrypto',background_crypto_workers:false,elapsed_ms:Date.now()-start,transport:'unsupported on Web'})],['insert',1,2,null]]));
})().catch(e=>{throw e});
