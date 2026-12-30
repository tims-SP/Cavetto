// Exercise actual npm graceful-fs plus the Node-shaped file API. 12 MiB
// exceeds the prior whole-file RPC ceiling; streams must stay incremental.
const fs=require('fs'),fsp=require('fs/promises'),graceful=require('graceful-fs'),assert=require('assert'),{Readable,Writable}=require('stream'),{pipeline}=require('stream/promises');
const state=v=>cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));
cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
const p='/fds';
const zlib=require('zlib');
const closeTask=(fd)=>new Promise((res,rej)=>graceful.close(fd,e=>e?rej(e):res()));
async function main(){
 require('./encoding-smoke.cjs');
 const start=performance.now();
 await fsp.mkdir(p,{recursive:true});
 await require('./fs-arguments-smoke.cjs')(p);
 // Non-wrapping quotas are stricter than Node's signed int32 conversion.
 const guard=await fsp.open(p+'/read-quota','w+');
 try {
   await assert.rejects(guard.read(Buffer.alloc(1),0,'4294967297',0),{code:'ERR_OUT_OF_RANGE'});
 } finally { await guard.close() }
 // Descriptor writes must be registered before a following flush or close,
 // even while another file is supplying the data.
 for (const method of ["writeFile", "appendFile"]) {
   const path = p + "/" + method;
   const fd = fs.openSync(path, "w");
   const write = new Promise((resolve, reject) => {
     fs[method](fd, Buffer.from(method), error => error ? reject(error) : resolve());
   });
   await Promise.all([write, closeTask(fd)]);
   assert.strictEqual(fs.readFileSync(path, "utf8"), method);
   fs.unlinkSync(path);
 }
 const delayedPath = p + "/delayed-write";
 const delayed = await fsp.open(delayedPath, "w");
 async function* delayedChunks() {
   await fsp.writeFile(p + "/independent", "payload");
   yield await fsp.readFile(p + "/independent");
 }
 const order = [];
 const writing = delayed.writeFile(delayedChunks()).then(() => order.push("write"));
 const flushing = delayed.datasync().then(() => order.push("flush"));
 await Promise.all([writing, flushing]);
 assert.deepStrictEqual(order, ["write", "flush"]);
 async function* broken() {
   throw Error("input failed");
 }
 await Promise.all([
   assert.rejects(delayed.appendFile(broken()), /input failed/),
   delayed.sync(),
 ]);
 await delayed.close();
 assert.strictEqual(fs.readFileSync(delayedPath, "utf8"), "payload");
 fs.unlinkSync(delayedPath);
 fs.unlinkSync(p + "/independent");
 // Cancellation before native dispatch must leave the file unchanged and
 // release the following flush and close, even with every slot occupied.
 const cancelPath = p + "/cancel-write";
 const cancelled = await fsp.open(cancelPath, "w");
 const controller = new AbortController();
 const busy = Array.from({length: 8}, () => cancelled.stat());
 const pendingWrite = cancelled.writeFile("not written", {signal: controller.signal});
 const syncAfterCancel = cancelled.sync();
 controller.abort();
 await Promise.all([
   ...busy,
   assert.rejects(pendingWrite, {code: "ABORT_ERR"}),
   syncAfterCancel,
   cancelled.close(),
 ]);
 assert.strictEqual(fs.readFileSync(cancelPath, "utf8"), "");
 fs.unlinkSync(cancelPath);
 // Utf8Stream.destroy() flushes and closes before the write callback
 // necessarily runs. A native close must not invalidate a submitted write.
 await Promise.all(Array.from({length:16},async (_,index)=>{
  const path=p+'/flush-'+index;
  const fd=fs.openSync(path,'w');
  const bytes=Buffer.from('pending '+index);
  const write=new Promise((resolve,reject)=>fs.write(fd,bytes,(error,count)=>error?reject(error):resolve(count)));
  const flush=new Promise((resolve,reject)=>fs.fsync(fd,error=>error?reject(error):resolve())).then(()=>closeTask(fd));
  const [count]=await Promise.all([write,flush]);
  assert.strictEqual(count,bytes.length);
  assert.deepStrictEqual(fs.readFileSync(path),bytes);
  fs.unlinkSync(path);
 }));
 const tmp=fs.mkdtempDisposableSync(p+'/tree-');
 const root=tmp.path;
 try{
  fs.mkdirSync(root+'/src/sub',{recursive:true});
  fs.writeFileSync(root+'/src/sub/a.txt','from source');
  fs.writeFileSync(root+'/src/skip.js','excluded');
  if (typeof process.getuid === 'function') {
    const previous=process.umask(0o200);
    try {
      fs.writeFileSync(root+'/mask','sample');
      assert.strictEqual(fs.statSync(root+'/mask').mode & 0o700,0o400);
      const masked=await fsp.open(root+'/mask-async','wx');
      try {
        assert.strictEqual((await masked.stat()).mode & 0o700,0o400);
      } finally {await masked.close();}
      await fsp.mkdir(root+'/maskedDir');
      assert.strictEqual((await fsp.stat(root+'/maskedDir')).mode & 0o700,0o500);
    } finally {process.umask(previous);}
    assert.strictEqual(process.umask(),previous);
    const file=root+'/src/sub/a.txt';
    const handle=await fsp.open(file,'r+');
    try {
      if(process.platform==='linux'){
        await handle.chown(-1,-1);
        fs.fchownSync(handle.fd,-1,-1);
        const link=root+'/src/sub/link';
        await fsp.symlink('./a.txt',link);
        assert.strictEqual((await fsp.readlink(link,{encoding:'buffer'})).toString(),'./a.txt');
        assert.strictEqual(fs.realpathSync(link),file);
        await fsp.chown(link,-1,-1);
        await fsp.lchown(link,-1,-1);
        assert.strictEqual((await fsp.lstat(link)).isSymbolicLink(),true);
        await fsp.unlink(link);
        await fsp.link(file,link);
        assert.strictEqual((await handle.stat()).nlink,2);
        assert.strictEqual(fs.statSync(link).ino,fs.statSync(file).ino);
        assert.strictEqual(fs.readFileSync(link,'utf8'),'from source');
        await assert.rejects(fsp.link(file,link),{code:'EEXIST'});
        await fsp.unlink(link);
        assert.strictEqual((await handle.stat()).nlink,1);
        await assert.rejects(fsp.lchmod(file,0o600),{code:'ERR_METHOD_NOT_IMPLEMENTED'});
      }
      await handle.chmod('600');
      assert.strictEqual((await handle.stat()).mode & 0o777,0o600);
      fs.fchmodSync(handle.fd,0o400);
      assert.strictEqual(fs.statSync(file).mode & 0o777,0o400);
      await new Promise((res,rej)=>fs.fchmod(handle.fd,0o600,e=>e?rej(e):res()));
      await handle.utimes(100,200);
      assert.strictEqual((await handle.stat()).mtimeMs,200000);
      fs.futimesSync(handle.fd,200,300);
      assert.strictEqual(fs.statSync(file).mtimeMs,300000);
    } finally {await handle.close();}
    await fsp.utimes(file,new Date(100000),'400');
    assert.strictEqual(fs.statSync(file).mtimeMs,400000);
    assert((await fsp.statfs(root,{bigint:true})).bsize > 0n);
  }
  fs.cpSync(root+'/src',root+'/sync',{recursive:true,preserveTimestamps:typeof process.getuid === 'function'});
  if (typeof process.getuid === 'function')assert.strictEqual(fs.statSync(root+'/sync/sub/a.txt').mtimeMs,400000);
  assert.strictEqual(fs.readFileSync(root+'/sync/sub/a.txt','utf8'),'from source');
  assert.throws(()=>fs.cpSync(root+'/src',root+'/src/new',{recursive:true}),{code:'ERR_FS_CP_EINVAL'});
  assert.throws(()=>fs.cpSync(root+'/src/sub/a.txt',root+'/sync/sub/a.txt',{force:false,errorOnExist:true}),{code:'ERR_FS_CP_EEXIST'});
  await fsp.cp(root+'/src',root+'/async',{recursive:true,filter:async file=>!file.endsWith('skip.js')});
  assert(!fs.existsSync(root+'/async/skip.js'));
  await new Promise((resolve,reject)=>fs.cp(root+'/src',root+'/cb',{recursive:true},err=>err?reject(err):resolve()));
  assert.deepStrictEqual(fs.globSync('**/*.txt',{cwd:root}).sort(),['async/sub/a.txt','cb/sub/a.txt','src/sub/a.txt','sync/sub/a.txt']);
  const files=[];
  for await(const entry of fsp.glob('**/*.js',{cwd:root,exclude:['sync/**']}))files.push(entry);
  assert.deepStrictEqual(files.sort(),['cb/skip.js','src/skip.js']);
  const found=await new Promise((resolve,reject)=>fs.glob('sub/*',{cwd:root+'/src',withFileTypes:true},(e,v)=>e?reject(e):resolve(v)));
  assert.strictEqual(found[0].name,'a.txt');
  assert(found[0].isFile());
  assert.strictEqual(fs.constants,fsp.constants);
  assert.strictEqual(fs.FileReadStream,fs.ReadStream);
 }finally{tmp.remove()}
 assert(!fs.existsSync(root));

 for(let i=0;i<16;i++)assert.throws(()=>fs.open(p+'/invalid-callback','w',null),e=>e.code==='ERR_INVALID_ARG_TYPE');
 assert(!fs.existsSync(p+'/invalid-callback'),'invalid callback must not start file mutation');

 await assert.rejects(fsp.open('/../outside','r'),e=>e.code==='EACCES');
 await assert.rejects(fsp.open('/CON','w'),e=>e.code==='EACCES');
 if(process.env.PROBE_FIFO==='1'){await assert.rejects(fsp.open('/special','r'),e=>e.code==='ENOTSUP');await assert.rejects(fsp.readFile('/special'),e=>e.code==='ENOTSUP');}
 // Native codec and portable fallback must enforce output budgets before materializing oversized buffers.
 const payload=Buffer.alloc(1024*1024,0),packed=zlib.gzipSync(payload);
 assert.throws(()=>zlib.gunzipSync(packed,{maxOutputLength:65536}),e=>e.code==='ERR_BUFFER_TOO_LARGE');
 assert.throws(()=>zlib.gunzipSync(packed,{windowBits:15,maxOutputLength:65536}),e=>e.code==='ERR_BUFFER_TOO_LARGE');
 await assert.rejects(new Promise((resolve,reject)=>zlib.gunzip(packed,{windowBits:15,maxOutputLength:65536},(e,b)=>e?reject(e):resolve(b))),e=>e.code==='ERR_BUFFER_TOO_LARGE');
 let output=0;
 await assert.rejects(pipeline(Readable.from([packed]),zlib.createGunzip({maxOutputLength:65536}),new Writable({write(b,_e,cb){output+=b.length;cb()}})),e=>e.code==='ERR_BUFFER_TOO_LARGE');
 assert(output<=65536,'codec output budget');

 // Burst past the simultaneous Rust job limit. The queue snapshots
 // submitted views even when the same JS buffer is immediately reused.
 const batch=await fsp.open(p+'/batch','w+');
 try{
  const byte=Buffer.alloc(1);
  const writes=[];
  for(let i=0;i<32;i++){
    byte[0]=i;
    writes.push(batch.write(byte,0,1,i));
  }
  byte[0]=255;
  await Promise.all(writes);
  assert.deepStrictEqual([...fs.readFileSync(p+'/batch')],Array.from({length:32},(_,i)=>i));
 }finally{await batch.close();}
 assert.strictEqual(fs.Utf8Stream.name,'Utf8Stream');
 assert.strictEqual(fs.Utf8Stream.length,0);
 assert.throws(()=>new fs.Utf8Stream({fd:1,contentMode:"other"}),{code:'ERR_INVALID_ARG_VALUE'});
 assert.throws(()=>new fs.Utf8Stream({fd:1,maxLength:-1}),{code:'ERR_OUT_OF_RANGE'});
 assert.throws(()=>fs.writeSync(1,'blocked'),{code:'EBADF'});

 const fd=await new Promise((res,rej)=>graceful.open(p+'/small','w+',(e,n)=>e?rej(e):res(n)));
 assert(Number.isInteger(fd));
 assert.strictEqual(fs.writeSync(fd,Buffer.from('abcdef'),0,6,null),6);
 let dest=Buffer.alloc(6,0x21);assert.strictEqual(fs.readSync(fd,dest,1,3,2),3);assert.strictEqual(dest.toString(),'!cde!!');
 assert.strictEqual(fs.writeSync(fd,'XY',1,'utf8'),2);
 const zero=Buffer.alloc(1);assert.strictEqual(fs.readSync(fd,zero,0,1,null),0); // positional writes did not alter cursor
 assert.strictEqual(fs.fstatSync(fd).size,6);
 const vectors=[Buffer.alloc(2),Buffer.alloc(4)];assert.strictEqual(fs.readvSync(fd,vectors,0),6);
 assert.strictEqual(Buffer.concat(vectors).toString(),'aXYdef');
 assert.strictEqual(fs.writevSync(fd,[Buffer.from('12'),Buffer.from('34')],2),4);
 fs.fsyncSync(fd);fs.ftruncateSync(fd,5);assert.strictEqual(fs.fstatSync(fd).size,5);
 await closeTask(fd);
 assert.throws(()=>fs.readSync(fd,Buffer.alloc(1),0,1,0),e=>e.code==='EBADF');
 const handle=await fsp.open(p+'/small','r+');
 assert.notStrictEqual(handle.fd,fd);
 const r=await handle.read({buffer:Buffer.alloc(5),position:0});assert.strictEqual(r.bytesRead,5);assert.strictEqual(r.buffer.toString(),'aX123');
 await handle.write('Ω',0,'utf8');
 await handle.datasync();
 await handle.close();assert.strictEqual(handle.fd,-1);await handle.close();
 await assert.rejects(handle.read(Buffer.alloc(1)),e=>e.code==='EBADF');
 // Bounded streaming write/read. Every chunk is a real descriptor operation.
 const total=12*1024*1024,chunk=64*1024;
 let chunks=0;
 const generated=Readable.from((function*(){for(let i=0;i<total/chunk;i++){chunks++;yield Buffer.alloc(chunk,i%251)}})());
 const ws=fs.createWriteStream(p+'/large',{highWaterMark:chunk});
 await pipeline(generated,ws);assert.strictEqual(ws.bytesWritten,total);assert.strictEqual(chunks,total/chunk);
 assert.strictEqual(fs.statSync(p+'/large').size,total);await assert.rejects(fsp.readFile(p+'/large'),e=>e.code==='EFBIG');
 let seen=0;
 const rs=fs.createReadStream(p+'/large',{highWaterMark:chunk});
 await pipeline(rs,new Writable({highWaterMark:chunk,write(b,_e,cb){for(let i=0;i<b.length;i++)if(b[i]!==Math.floor((seen+i)/chunk)%251)return cb(Error('stream content mismatch'));seen+=b.length;cb()}}));
 assert.strictEqual(seen,total);assert.strictEqual(rs.bytesRead,total);
 const range=[];for await(const b of fs.createReadStream(p+'/large',{start:chunk-3,end:chunk+2,highWaterMark:2}))range.push(b);
 assert.deepStrictEqual(Buffer.concat(range),Buffer.from([0,0,0,1,1,1]));
 // Dispose a stream during I/O and ensure descriptor close on error.
 const doomed=fs.createReadStream(p+'/large',{highWaterMark:chunk});
 await new Promise((resolve,reject)=>{doomed.once('data',()=>doomed.destroy());doomed.on('error',reject);doomed.on('close',resolve)});
 // Real graceful-fs stream constructor (wraps Node-shaped ReadStream).
 let graceBytes=0;await pipeline(graceful.createReadStream(p+'/small'),new Writable({write(b,_e,cb){graceBytes+=b.length;cb()}}));assert.strictEqual(graceBytes,5);
 // Descriptor table must be bounded and IDs must not alias.
 const held=[];for(let i=0;i<128;i++)held.push(await fsp.open(p+'/small','r'));
 await assert.rejects(fsp.open(p+'/small','r'),e=>e.code==='EMFILE');
 assert.strictEqual(new Set(held.map(h=>h.fd)).size,128);
 for(const h of held.slice(8))await h.close();
 await held[7].close();held[7]=await fsp.open(p+'/large','r');
 const {WASI}=process.getBuiltinModule('wasi');
 fs.mkdirSync(p+'/original');
 const wasi=new WASI({version:'preview1',stdin:held[0].fd,preopens:{'/app':p,'/fixed':p+'/original'}});
 const memory=new WebAssembly.Memory({initial:1});
 wasi.initialize({exports:{memory}});
 const api=wasi.wasiImport;
 const view=new DataView(memory.buffer);
 if(process.platform==='win32'){
   assert.strictEqual(api.fd_readdir(3,32,64,0n,24),52);
 }else{
   assert.strictEqual(api.fd_readdir(3,32,64,0n,24),0);
   assert(view.getUint32(24,true)>0);
   fs.renameSync(p+'/original',p+'/moved');
   fs.mkdirSync(p+'/original');
   fs.writeFileSync(p+'/original/other','x');
   const beforeSwap=new Uint8Array(memory.buffer,0,128).slice();
   assert.strictEqual(api.fd_readdir(4,32,64,0n,24),8);
   assert.deepStrictEqual(new Uint8Array(memory.buffer,0,128),beforeSwap);
 }
 view.setUint32(0,96,true);view.setUint32(4,1,true);
 assert.strictEqual(api.fd_pread(0,0,1,0n,8),0);
 assert.strictEqual(api.fd_tell(0,16),0);
 assert.strictEqual(view.getBigUint64(16,true),0n);
 const privateBuffer=Buffer.alloc(8*1024*1024);
 // The actual OS request may finish before revoke, but this result has not
 // been delivered to JS. Revocation must suppress it even in that case.
 const watch=fs.watch(p,{recursive:true});
 const changes=[];
 watch.on('change',(kind,name)=>changes.push([kind,name]));
 const watchError=new Promise(resolve=>watch.once('error',resolve));
 const pending=held[7].read(privateBuffer,0,privateBuffer.length,0).then(v=>({ok:v}),e=>({error:e}));

 const proceed=new Promise(resolve=>{globalThis.__cavettoReceive=()=>{resolve();return JSON.stringify({accepted:true})}});
 state({status:'FD_READY_REVOKE',held:8,fd:held[0].fd});await proceed;
 const late=await pending;assert(late.error&&(late.error.code==='EACCES'||late.error.code==='EBADF'));
 assert.strictEqual(privateBuffer[65536],0,'revoked pending result mutated guest buffer');
 const prior=new Uint8Array(memory.buffer,0,128).slice();
 for(const status of [api.fd_readdir(3,32,64,0n,24),api.fd_seek(0,1n,0,16),api.fd_tell(0,16),api.fd_filestat_get(0,32),
   api.fd_pread(0,0,1,0n,8),api.fd_pwrite(0,0,1,0n,8),api.fd_filestat_set_size(0,1n),
   api.fd_sync(0),api.fd_datasync(0),api.fd_allocate(0,0n,1n),api.fd_advise(0,0n,1n,0),
   api.fd_filestat_set_times(0,1n,1n,5),api.fd_fdstat_get(0,32),api.fd_fdstat_set_flags(0,1),
   api.fd_fdstat_set_rights(0,0n,0n)]){
   assert(status===2||status===8,'expected EACCES or EBADF from revoked WASI descriptor, got '+status);
 }
 assert.deepStrictEqual(new Uint8Array(memory.buffer,0,128),prior);

 for(const h of held.slice(0,8)){await assert.rejects(h.read(Buffer.alloc(1)),e=>e.code==='EACCES'||e.code==='EBADF');try{await h.close()}catch(e){assert.strictEqual(e.code,'EBADF')}}
 await assert.rejects(fsp.open(p+'/small','r'),e=>e.code==='EACCES');
 assert.strictEqual((await watchError).code,'EACCES');
 assert.deepStrictEqual(changes,[]);
 await new Promise(resolve=>setTimeout(resolve,40));
 assert(!process.getActiveResourcesInfo().includes('FSEventWrap'));
 state({status:'PASS',bytes:total,range:6,descriptor_cap:128,revoked:8,pending_result_denied:true,codec_budget:true,elapsed_ms:performance.now()-start});
}
main().catch(e=>state({status:'FAIL',error:String(e),stack:e.stack}));
