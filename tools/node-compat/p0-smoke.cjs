// Explicit entry selects real Node implementation, not node-fetch's browser shim.
const fetch=require('node-fetch/lib/index.js'),jsonfile=require('jsonfile');
const fs=require('fs'),fsp=require('fs/promises'),dns=require('dns/promises'),zlib=require('zlib'),assert=require('assert');
const cfg=process.env;
const state=v=>cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));
cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
async function main(){
 const start=performance.now();
 await fsp.mkdir('/test',{recursive:true});
 await jsonfile.writeFile('/test/test.json',{name:'cavetto',n:42});
 assert.deepStrictEqual(await jsonfile.readFile('/test/test.json'),{name:'cavetto',n:42});
 assert.strictEqual(fs.statSync('/test/test.json').isFile(),true);
 assert.deepStrictEqual(await fsp.readdir('/test'),['test.json']);
 await assert.rejects(fsp.readFile('/../outside'),e=>e.code==='EACCES');
 if(cfg.BENCH_TEST_SYMLINK==='1')await assert.rejects(fsp.readFile('/escape/secret'));
 const addresses=await dns.lookup('localhost',{all:true});assert(addresses.some(x=>x.address==='127.0.0.1'||x.address==='::1'));
 await assert.rejects(dns.lookup('ungranted.invalid'),e=>e.code==='EACCES');
 const data=Buffer.alloc(1024000,42),zstart=performance.now(),packed=zlib.gzipSync(data);
 assert(zlib.gunzipSync(packed).equals(data));const zlib_ms=performance.now()-zstart;
 assert.throws(()=>zlib.gunzipSync(packed,{maxOutputLength:1024}),e=>e.code==='ERR_BUFFER_TOO_LARGE');
 const asyncPacked=await new Promise((resolve,reject)=>zlib.gzip(data,(e,v)=>e?reject(e):resolve(v)));assert(zlib.gunzipSync(asyncPacked).equals(data));
 const url=(cfg.BENCH_TLS==='1'?'https':'http')+'://127.0.0.1:'+cfg.BENCH_PORT;
 const hstart=performance.now(),count=Number(cfg.BENCH_CONNECTIONS||32);
 const results=await Promise.all(Array.from({length:count},async()=>{const res=await fetch(url+'/gzip');assert.strictEqual(res.status,200);const body=await res.json();assert.deepStrictEqual(body,{value:42,kind:'real-node-http'});return body.value}));
 assert.strictEqual(results.length,count);
 const http_ms=performance.now()-hstart;
 const globalResponse=await globalThis.fetch(url+'/gzip');
 assert(globalResponse instanceof Response);
 assert.strictEqual(globalResponse.headers.get('content-type'),'application/json');
 assert.deepStrictEqual(await globalResponse.json(),{value:42,kind:'real-node-http'});
 await assert.rejects(globalThis.fetch(url.replace(':'+cfg.BENCH_PORT,':1')+'/gzip'),e=>e.code==='EACCES'||String(e).includes('EACCES'));
 // A request to another port must be denied without entering the reactor.
 await assert.rejects(fetch(url.replace(':'+cfg.BENCH_PORT,':1')+'/gzip'),e=>e.code==='EACCES'||String(e).includes('EACCES'));
 await fsp.unlink('/test/test.json');await fsp.rmdir('/test');
 const proceed=new Promise(resolve=>{globalThis.__cavettoReceive=()=>{resolve();return JSON.stringify({accepted:true})}});
 state({status:'P0_READY_REVOKE'});await proceed;
 await assert.rejects(fsp.readFile('/test/test.json'),e=>e.code==='EACCES');
 await assert.rejects(dns.lookup('localhost'),e=>e.code==='EACCES');
 state({status:'PASS',revoked_filesystem:true,revoked_dns:true,workload:'http-fs-dns-zlib',connections:count,http_ms,zlib_ms,bytes:data.length,compressed_bytes:packed.length,elapsed_ms:performance.now()-start});
}
main().catch(e=>state({status:'FAIL',error:String(e),stack:e.stack}));
