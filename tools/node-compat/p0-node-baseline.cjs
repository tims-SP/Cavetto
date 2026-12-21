// Same original npm HTTP client and payload on normal Node, no Cavetto policy tests.
const fetch=require('node-fetch/lib/index.js'),zlib=require('node:zlib'),assert=require('node:assert');
(async()=>{const count=Number(process.env.BENCH_CONNECTIONS||1000),input=Buffer.alloc(1024000,42),begin=performance.now();
const packed=zlib.gzipSync(input);assert(zlib.gunzipSync(packed).equals(input));const zlib_ms=performance.now()-begin;
const url=(process.env.BENCH_TLS==='1'?'https':'http')+'://127.0.0.1:'+process.env.BENCH_PORT+'/gzip',start=performance.now();
const results=await Promise.all(Array.from({length:count},async()=>{const r=await fetch(url);assert.strictEqual(r.status,200);assert.deepStrictEqual(await r.json(),{value:42,kind:'real-node-http'})}));
console.log('result='+JSON.stringify({status:'PASS',connections:results.length,http_ms:performance.now()-start,zlib_ms,compressed_bytes:packed.length}));})().catch(e=>{console.error(e);process.exitCode=1});
