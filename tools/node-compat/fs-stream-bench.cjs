// Same sequential bounded-chunk workload on original Node and Cavetto Core.
// This is a workload comparison including JS scheduling and file I/O, not
// a raw disk benchmark. Core paths are virtual; Node uses a private temp dir.
const fs=require('fs'),fsp=require('fs/promises'),assert=require('assert');
const {Readable,Writable}=require('stream'),{pipeline}=require('stream/promises');
const native=typeof cavettoEmit==='function';
const state=v=>{if(native)cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));else console.log('result='+JSON.stringify(v))};
if(native)cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
(async()=>{
 const root=native?'/fs-stream-perf':fs.mkdtempSync(require('path').join(require('os').tmpdir(),'cavetto-stream-'));
 if(native)await fsp.mkdir(root,{recursive:true});
 const file=root+'/blob.bin',bytes=64*1024*1024,size=64*1024;let report;
 try{
   let sent=0,seen=0;
   const source=Readable.from((function*(){for(let i=0;i<bytes/size;i++){sent+=size;yield Buffer.alloc(size,i%251)}})());
   const start=performance.now();await pipeline(source,fs.createWriteStream(file,{highWaterMark:size}));const write_ms=performance.now()-start;
   const begin=performance.now();
   await pipeline(fs.createReadStream(file,{highWaterMark:size}),new Writable({highWaterMark:size,write(chunk,_e,cb){
     for(const k of [0,Math.floor(chunk.length/2),chunk.length-1]){if(chunk[k]!==Math.floor((seen+k)/size)%251)return cb(Error('stream data mismatch'))}
     seen+=chunk.length;cb();
   }}));const read_ms=performance.now()-begin;
   assert.strictEqual(sent,bytes);assert.strictEqual(seen,bytes);
   report={status:'PASS',bytes,chunk:size,write_ms,read_ms};
 }finally{await fsp.unlink(file);await fsp.rmdir(root)}
 state(report);
})().catch(e=>{state({status:'FAIL',error:String(e)});if(!native)process.exitCode=1});
