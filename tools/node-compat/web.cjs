globalThis.global=globalThis;globalThis.process=require('./pure-process.cjs');globalThis.Buffer=require('buffer').Buffer;
const abort=require('abort-controller');globalThis.AbortController=abort.AbortController;globalThis.AbortSignal=abort.AbortSignal;
const {EventEmitter}=require('events'),{Readable,Writable,Transform}=require('stream'),{pipeline}=require('stream/promises');
const zlib=require('./zlib.cjs');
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
 check(typeof __cavettoNodeControl==='undefined','raw host unavailable');
 cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify({status:'PASS',bytes,compressed_bytes:compressed.length,codec_budget:true,elapsed_ms:Date.now()-start,transport:'unsupported on Web'})],['insert',1,2,null]]));
})().catch(e=>{throw e});
