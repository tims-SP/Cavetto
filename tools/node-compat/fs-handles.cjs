// Node-shaped descriptor operations over opaque native generation-owned IDs.
// JS only manages argument normalization and stream backpressure.
const {Buffer}=require('buffer');
const {finishRequest}=require('./request-completion.ts');
const {rawBytes}=require('./buffer-read.ts');
const {Readable,Writable,finished}=require('stream');
const {taskSync,taskAsync}=require('./bridge.cjs');
const {ownership,permissions,descriptor,timestamp,creationMode,lengthOption}=require('./fs-metadata.ts');
const {assertEncoding,assertFileSignal,fileOptions}=require('./fs-directory.ts');
const {readArgs,readOptions,destination}=require('./fs-read-args.cjs');
const {activeFileStream,fileWebStream,stopFileStream}=require('./fs-web-stream.ts');
const {MAX,fail,rangeError,pos,view,toBytes,writeArgs,readvBuf,scatter}=require('./fs-write-args.cjs');
const {writeStreamChunks}=require('./fs-stream-write.ts');
const mode=(v,def=0o666)=>v===undefined||v===null?def:permissions(v);
const {stringToFlags:checkFlags}=require('./fs-flags.ts');
const id=v=>{if(typeof v!=='number')throw fail('The "fd" argument must be of type number. Received '+require('./argument-errors.ts').received(v));if(!Number.isSafeInteger(v)||(v<3&&v!==1))throw fail('invalid file descriptor','EBADF');return v};
const mustCallback=cb=>{if(typeof cb!=='function')throw fail('callback required');return cb};
const wrap=(start,cb)=>{mustCallback(cb);finishRequest(start(),v=>cb(null,v),e=>cb(e))};
function completeIO(request,cb,buffer,count){
 finishRequest(request,result=>cb(null,result[count],buffer),error=>cb(error,0,buffer));
}
function vectorCallback(position,cb){
 cb||=position;
 if(typeof cb!=='function')throw fail('The "cb" argument must be of type function. Received '+require('./argument-errors.ts').received(cb));
 return cb;
}
const wrapVoid=(start,cb)=>{mustCallback(cb);finishRequest(start(),()=>cb(null),e=>cb(e))};
function badFd(error,op){
 const syscall=({stat:'fstat',utimes:'futime',chmod:'fchmod',chown:'fchown',
   truncate:'ftruncate',sync:'fsync',datasync:'fdatasync'})[op]||op;
 if(error&&error.code==='EBADF'){
  error.errno=-9;
  error.syscall=syscall;
  error.message='EBADF: bad file descriptor, '+syscall;
 }
 return error;
}
function call(op,fd,args=[],bytes,onCloseAccepted){
 return taskAsync('fs.fd.'+op,[id(fd),...args],bytes,undefined,onCloseAccepted).catch(e=>{throw badFd(e,op)});
}
// These helpers opened the file themselves and have no caller to retry a
// rejected submission. All their descriptor operations are already settled.
async function releaseTemporary(fd){
 let accepted=false;
 try{await call('close',fd,[],undefined,()=>{accepted=true})}
 catch(error){
   if(!accepted && error.code==='ENOBUFS'){
     try{sync('close',fd)}catch{ /* Preserve the original admission error. */ }
   }
   throw error;
 }
}
function sync(op,fd,args=[],bytes){
 try{return taskSync('fs.fd.'+op,[id(fd),...args],bytes)}
 catch(e){throw badFd(e,op)}
}
// Rust allocates monotonically increasing, generation-owned descriptor
// identities. Holding the number here never keeps the FileHandle alive.
const collectedFiles=new FinalizationRegistry(fd=>{
 try{sync('close',fd)}catch(error){
  if(error.code!=='EBADF')process.emitWarning('Failed to close file descriptor '+fd+': '+error.message);
  return;
 }
 emitCloseOnGcWarning(fd);
});
let dep0137Warned=false;
function emitCloseOnGcWarning(id){
 process.emitWarning(
  'Closing file descriptor '+id+' on garbage collection',
  'Warning');
 if(dep0137Warned)return;
 dep0137Warned=true;
 process.emitWarning(
  'Closing a FileHandle object on garbage collection is deprecated. ' +
  'Please close FileHandle objects explicitly using ' +
  'FileHandle.prototype.close(). In the future, an error will be ' +
  'thrown if a file descriptor is closed during garbage collection.',
  'DeprecationWarning','DEP0137');
}
function install(fs,promises,Stats,name,decorate,output,gather,abort){
 // Numeric fstat records keep readFile size discovery on the same descriptor
 // when an internal test intercepts the stat completion (size is slot 8).
 const statFields=['dev','mode','nlink','uid','gid','rdev','blksize','ino','size','blocks'];
 const record=m=>{const stats=new Stats(m);return Float64Array.from(statFields,k=>stats[k]??0)};
 const binding={fstat(fd,bigint,req){
   if(bigint)throw fail('BigInt fstat not supported');
   if(!req)return record(sync('stat',fd));
   finishRequest(call('stat',fd).then(record),v=>req.oncomplete(null,v),e=>req.oncomplete(e));
   return req;
 }};
 Object.defineProperty(fs,Symbol.for('cavetto.fs.binding'),{value:binding});
 // The realm has virtual standard streams. Never query host fd 0/1/2.
 function standardStats(fd){
   if(fd!==0&&fd!==1&&fd!==2)return;
   return new Stats(0,fd===0?0o010400:0o010200,1,0,0,0,4096,fd+1);
 }
 function openS(p,flags='r',m){p=name(p);try{return taskSync('fs.fd.open',[p,checkFlags(flags),creationMode(mode(m),0o666)])}catch(e){throw decorate(e,'open',p)}}
 // Paths in open requests have already been bound by name(). A provider
 // name captured at virtual root may still look relative.
 function openRequest(path,flags,m){
   return [path,checkFlags(flags),creationMode(mode(m),0o666)];
 }
 async function submitOpen(request,signal){
   try{return await taskAsync('fs.fd.open',request,undefined,signal?()=>abort(signal):undefined)}
   catch(e){throw decorate(e,'open',request[0])}
 }
 async function openA(p,flags='r',m){return submitOpen(openRequest(name(p),flags,m))}
 function readS(fd,r){const data=sync('read',fd,[r.length,r.position]);r.bytes.set(data,r.offset);return data.length}
 async function readA(fd,r){const data=await call('read',fd,[r.length,r.position]);r.bytes.set(data,r.offset);return {bytesRead:data.length,buffer:r.buffer}}
 function writeS(fd,r){return sync('write',fd,[r.position],r.bytes)}
 async function writeA(fd,r){return {bytesWritten:await call('write',fd,[r.position],r.bytes),buffer:r.buffer}}
 function vectorPosition(position){return pos(typeof position==='number'?position:null)}
 function readvS(fd,buffers,position){
  const {views,length}=readvBuf(buffers);
  return scatter(sync('read',fd,[length,vectorPosition(position)]),views,length);
 }
 async function readvA(fd,buffers,position,vector){
  const {views,length}=vector??readvBuf(buffers);
  const data=await call('read',fd,[length,vectorPosition(position)]);
  return {bytesRead:scatter(data,views,length),buffers};
 }
 function writevS(fd,buffers,position){
  const {views,length}=readvBuf(buffers);
  if(!views.length)return 0;
  return sync('write',fd,[vectorPosition(position)],Buffer.concat(views,length));
 }
 async function writevA(fd,buffers,position,vector){
  const {views,length}=vector??readvBuf(buffers);
  // Only an empty vector is a no-op. A nonempty list of zero-length
  // views still passes through the descriptor's normal grant checks.
  if(!views.length)return {bytesWritten:0,buffers};
  const bytesWritten=await call('write',fd,[vectorPosition(position)],Buffer.concat(views,length));
  return {bytesWritten,buffers};
 }
 function readFailure(e){throw e.code==='EISDIR'?decorate(e,'read'):e}
 function readSyncBytes(fd){
   try{return sync('readFile',fd)}catch(e){return readFailure(e)}
 }
 function readBytes(fd,signal){
   return taskAsync('fs.fd.readFile',[id(fd)],undefined,signal?()=>abort(signal):undefined)
     .catch(error=>readFailure(badFd(error,'readFile')));
 }
 function fileSize(stats){return (stats[1]&0o170000)===0o100000?stats[8]:0}
 function finishRead(target,data,o){
  if(target.byteLength<data.byteLength)throw fail("The property 'options.buffer.byteLength' is smaller than the file size of "+data.byteLength+" bytes. Received "+target.byteLength,'ERR_INVALID_ARG_VALUE');
  target.set(data);
  return output(target.subarray(0,data.byteLength),o);
 }
 // Opening a directory read-only succeeds on Linux. Our regular-file
 // provider refuses it earlier, so readFile must report the read stage.
 function readOpenError(e,flags){
   return e.code==='EISDIR'&&(flags&3)===0?decorate(e,'read'):e;
 }
 function bufferedSync(p,o,x,flags){
  const own=typeof p!=='number';
  let fd;
  if(own){try{fd=openS(p,flags)}catch(e){throw readOpenError(e,flags)}}
  else fd=id(p);
  try{
   if(x===undefined)return output(readSyncBytes(fd),o);
   const size=fileSize(binding.fstat(fd,false));
   const target=destination(x,size);
   const data=readSyncBytes(fd);
   return finishRead(target,data,o);
  }finally{if(own)sync('close',fd)}
 }
 async function bufferedAsync(p,o,x,flags){
  const own=typeof p!=='number';
  const signal=o.signal;
  // A readFile flag can truncate or create a file. Bind the path before
  // polling user code and recheck cancellation when the open actually starts.
  const request=own?openRequest(p,flags):undefined;
  abort(signal);
  let fd;
  if(own){try{fd=await submitOpen(request,signal)}catch(e){throw readOpenError(e,flags)}}
  else fd=id(p);
  try{
   if(own)abort(signal);
   if(x===undefined){
    const data=await readBytes(fd,signal);
    abort(signal);
    return output(data,o);
   }
   const size=await new Promise((resolve,reject)=>binding.fstat(fd,false,{oncomplete(err,stats){if(err)reject(err);else resolve(fileSize(stats))}}));
   abort(signal);
   const target=destination(x,size);
   abort(signal);
   const data=await readBytes(fd,signal);
   abort(signal);
   return finishRead(target,data,o);
  }finally{if(own)await releaseTemporary(fd)}
 }
 // Hold the original handle independently of the public stream fields.
 // A stream may still have corked data before its first descriptor job.
 const attached=new WeakMap();
 let attachStream,detachStream;
 // The public constructor alone cannot grant a reserved cleanup slot.
 const managed=Symbol('managed file');
 class FileHandle extends require('events').EventEmitter{
   #fd;#closePromise;#pending=0;#finishClose;#managed;#retryClose;
   #streams=new Set();
   static {
     attachStream=(owner,handle)=>{
       if(!(#fd in handle)||handle.#fd<0||handle.#closePromise){
         throw Object.assign(Error('file closed'),{code:'EBADF',syscall:'open'});
       }
       handle.#streams.add(owner);
       attached.set(owner,handle);
       return handle.#fd;
     };
     detachStream=(owner,handle)=>{
       attached.delete(owner);
       if(handle.#streams.delete(owner))handle.#finishClose?.();
     };
     require("./file-transfer.ts").registerFiles({
       fd(value) {
         if (!value || typeof value !== "object" || !(#fd in value)) return undefined;
         if (value.#fd < 0 || value.#pending > 0 || value.#closePromise !== undefined || activeFileStream(value) || value.#streams.size) return -1;
         return value.#fd;
       },
       // Worker readFile may fill a caller's buffer exactly. Probe the
       // current offset without consuming a byte on a too-small destination.
       probe(value) {
         return value.#run('read',async fd=>{
           const at=Number(await call('seek',fd,['0',1]));
           return (await call('read',fd,[1,pos(at)])).length>0;
         });
       },
       move(value) {
         const moved = new FileHandle(value.#fd,value.#managed?managed:undefined);
         collectedFiles.unregister(value);
         value.#fd = -1;
         return moved;
       },
     });
   }
   constructor(fd,source=undefined){
     super();
     this.#fd=id(fd);
     this.#managed=source===managed;
     collectedFiles.register(this,this.#fd,this);
   }
   get fd(){return this.#fd}
   #run(syscall,f){
     if(this.#fd<0)return Promise.reject(Object.assign(Error('file closed'),{code:'EBADF',syscall}));
     let p;
     this.#pending++;
     try{p=Promise.resolve(f(this.#fd))}catch(e){p=Promise.reject(e)}
     const settled=()=>{if(--this.#pending===0)this.#finishClose?.()};
     p.then(settled,settled);
     return p;
   }
   read(buffer=Buffer.alloc(16384),offset,length,position){return this.#run('read',fd=>readA(fd,readArgs(buffer,offset,length,position)))}
   write(data,offset,length,position){
     return this.#run('write',fd=>{
       // Empty views need no offset normalization. Still send the zero-byte
       // operation through the descriptor's normal generation and grant checks.
       if(ArrayBuffer.isView(data)){
         const bytes=rawBytes(data);
         if(!bytes.byteLength)return writeA(fd,{buffer:data,bytes,position:null});
       }
       return writeA(fd,writeArgs(data,offset,length,position));
     });
   }
   readv(buffers,p){return this.#run('readv',fd=>readvA(fd,buffers,p))}
   writev(buffers,p){return this.#run('writev',fd=>writevA(fd,buffers,p))}
   chown(uid,gid){return this.#run('fchown',async fd=>{await call('chown',fd,ownership(uid,gid))})}
   chmod(mode){return this.#run('fchmod',async fd=>{await call('chmod',fd,[permissions(mode)])})}
   utimes(at,mt){return this.#run('futimes',async fd=>{await call('utimes',fd,[timestamp(at),timestamp(mt)])})}
   stat(o){
     if(!this||typeof this!=='object'||!(#fd in this))return Promise.reject(Object.assign(
       Error('handle must be an instance of FileHandle'),{code:'ERR_INTERNAL_ASSERTION'}));
     return this.#run('fstat',async fd=>{
       const bigint=o?.bigint===true;
       return Stats.fromMetadata(await call('stat',fd,[bigint]),{bigint});
     });
   }
   truncate(length=0){return this.#run('ftruncate',async fd=>{await call('truncate',fd,[lengthOption(length)])})}
   sync(){return this.#run('fsync',async fd=>{await call('sync',fd)})}
   datasync(){return this.#run('fdatasync',async fd=>{await call('datasync',fd)})}
   readFile(input){return this.#run('readFile',fd=>{
     const o=readOptions(input);
     return bufferedAsync(fd,o,o.buffer);
   })}
   readLines(options=undefined){
     const {Interface}=require('./readline.ts');
     return new Interface({input:this.createReadStream(options),crlfDelay:Infinity});
   }
   readableWebStream(options={}){
     return fileWebStream(this,options,()=>this.#fd<0?'closed':this.#closePromise?'closing':undefined);
   }
   writeFile(d,o){return this.#run('writeFile',fd=>{
     const options=writeOptions(o,false);
     // Like node:fs/promises, validate flush on a caller-owned handle
     // without taking ownership or scheduling an extra fsync.
     validateWrite(d,options,true);
     return writeDescriptor(fd,d,options);
   })}
   appendFile(d,o){return this.writeFile(d,o)} // Same descriptor flags/cursor as Node.
   [Symbol.asyncDispose]() {return this.close()}
   #release(fd){
     if(!this.#managed)return call('close',fd);
     let accepted=false;
     return call('close',fd,[],undefined,()=>{
       accepted=true;
       collectedFiles.unregister(this);
     }).catch(error=>{
       // No native job owns an unadmitted descriptor. Keep the finalizer
       // and allow an explicit close retry without reopening the stream.
       if(!accepted && error.code==='ENOBUFS'){
         this.#retryClose=fd;
         this.#closePromise=undefined;
       }
       throw error;
     });
   }
   close(){
     if(this.#retryClose!==undefined){
       const fd=this.#retryClose;
       this.#retryClose=undefined;
       return this.#closePromise=this.#release(fd);
     }
     if(this.#closePromise)return this.#closePromise;
     if(this.#fd<0)return Promise.resolve();
     if(!this.#managed)collectedFiles.unregister(this);
     const fd=this.#fd;
     this.#closePromise=new Promise((resolve,reject)=>{
       this.#finishClose=()=>{
         if(this.#pending||this.#streams.size)return;
         this.#finishClose=undefined;
         this.#fd=-1;
         this.#release(fd).then(resolve,reject);
       };
     });
     // Publish one promise before any stream can release its reference.
     // Readers stop now. Writers finish their queued writes and optional
     // flush before releasing the descriptor, including autoClose:false.
     this.#finishClose();
     stopFileStream(this);
     for(const owner of this.#streams){
       if(owner instanceof WriteStream){
         try{endWriteStream(owner)}catch(error){owner.destroy(error)}
       }else owner.destroy();
     }
     this.emit('close');
     return this.#closePromise;
   }
   createReadStream(o){return new ReadStream(null,{...o,fd:this})}
   createWriteStream(o){return new WriteStream(null,{...o,fd:this})}
 }
 Object.assign(fs,{
   openSync:openS,open(p,flags,m,cb){if(typeof flags==='function'){cb=flags;flags='r';m=undefined}else if(typeof m==='function'){cb=m;m=undefined}mustCallback(cb);p=name(p);flags=checkFlags(flags??'r');m=mode(m);wrap(()=>openA(p,flags,m),cb)},
   closeSync(fd){sync('close',fd)},close(fd,cb){id(fd);wrapVoid(()=>call('close',fd),cb)},
   readSync(fd,buffer,offset,length,position){
     if(arguments.length===3&&offset!=null&&(typeof offset!=='object'||Array.isArray(offset)))throw fail('The "options" argument must be of type object. Received '+require('./argument-errors.ts').received(offset));
     return readS(fd,readArgs(buffer,offset,length,position));
   },
   read(fd,buffer,offset,length,position,cb){
     // Node supports positional form, (fd, buffer, options, cb),
     // (fd, options, cb) and (fd, cb).
     descriptor(fd);
     if(typeof buffer==='function'){cb=buffer;buffer=Buffer.alloc(16384)}
     else if(typeof offset==='function'){cb=offset;offset=undefined;buffer??=Buffer.alloc(16384)}
     else if(typeof length==='function'){cb=length;length=undefined}
     else if(arguments.length===5&&typeof position==='function'){cb=position;position=undefined}
     mustCallback(cb);
     const request=readArgs(buffer,offset,length,position);
     completeIO(readA(fd,request),cb,request.buffer,'bytesRead');
   },
   writeSync(fd,data,offset,length,position){return writeS(fd,writeArgs(data,offset,length,position))},
   write(fd,data,offset,length,position,cb){
     descriptor(fd);
     if(typeof offset==='function'){cb=offset;offset=undefined}
     else if(typeof length==='function'){cb=length;length=undefined}
     else if(typeof position==='function'){cb=position;position=undefined}
     mustCallback(cb);
     const request=writeArgs(data,offset,length,position);
     completeIO(writeA(fd,request),cb,request.buffer,'bytesWritten');
   },
   readvSync:readvS,writevSync:writevS,
   readv(fd,buffers,p,cb){
     descriptor(fd);
     const vector=readvBuf(buffers);
     cb=vectorCallback(p,cb);
     completeIO(readvA(fd,buffers,p,vector),cb,buffers,'bytesRead');
   },
   writev(fd,buffers,p,cb){
     descriptor(fd);
     const vector=readvBuf(buffers);
     cb=vectorCallback(p,cb);
     if(!vector.views.length){process.nextTick(cb,null,0,buffers);return}
     completeIO(writevA(fd,buffers,p,vector),cb,buffers,'bytesWritten');
   },
   fchownSync(fd,uid,gid){sync('chown',descriptor(fd),ownership(uid,gid))},
   fchown(fd,uid,gid,cb){
     descriptor(fd);const ids=ownership(uid,gid);
     wrapVoid(()=>call('chown',fd,ids),cb);
   },
   fchmodSync(fd,mode){sync('chmod',descriptor(fd),[permissions(mode)])},
   fchmod(fd,mode,cb){
     descriptor(fd);const bits=permissions(mode);
     wrapVoid(()=>call('chmod',fd,[bits]),cb);
   },
   futimesSync(fd,at,mt){sync('utimes',descriptor(fd),[timestamp(at),timestamp(mt)])},
   futimes(fd,at,mt,cb){
     descriptor(fd);const times=[timestamp(at),timestamp(mt)];
     wrapVoid(()=>call('utimes',fd,times),cb);
   },
   fstatSync(fd,o){
     const bigint=o?.bigint===true;
     return Stats.fromMetadata(standardStats(fd)??sync('stat',fd,[bigint]),{bigint});
   },
   fstat(fd,o,cb){
     if(typeof o==='function'){cb=o;o=undefined}
     const standard=standardStats(fd);
     if(!standard)id(fd);
     const bigint=o?.bigint===true;
     wrap(()=> (standard?Promise.resolve(standard):call('stat',fd,[bigint])).then(m=>Stats.fromMetadata(m,{bigint})),cb);
   },
   ftruncateSync(fd,n=0){sync('truncate',id(fd),[lengthOption(n)])},
   ftruncate(fd,n,cb){
     if(typeof n==='function'){cb=n;n=0}
     const fdv=id(fd);
     const len=lengthOption(n===undefined?0:n);
     wrapVoid(()=>call('truncate',fdv,[len]),cb);
   },
   fsyncSync(fd){sync('sync',fd)},fsync(fd,cb){wrapVoid(()=>call('sync',fd),cb)},
   fdatasyncSync(fd){sync('datasync',fd)},fdatasync(fd,cb){wrapVoid(()=>call('datasync',fd),cb)},
 });
 for(const [method,count,data] of [['read','bytesRead','buffer'],['write','bytesWritten','buffer'],['readv','bytesRead','buffers'],['writev','bytesWritten','buffer']]) {
   const op=fs[method];
   Object.defineProperty(op,require('util').promisify.custom,{configurable:true,value:(...args)=>new Promise((resolve,reject)=>{
     op(...args,(error,n,b)=>error?reject(error):resolve({[count]:n,[data]:b}));
   })});
 }
 promises.open=async(p,flags='r',m)=>new FileHandle(await openA(p,flags,m),managed);
 const readFileSync=fs.readFileSync,writeFileSync=fs.writeFileSync,appendFileSync=fs.appendFileSync;
 const readFile=promises.readFile,writeFile=promises.writeFile,appendFile=promises.appendFile;
 const emptyPathError=()=>Object.assign(Error("ENOENT: no such file or directory, open ''"),{errno:-2,code:'ENOENT',syscall:'open',path:''});
 const isEmpty = p => p === '' || (Buffer.isBuffer(p) && p.length === 0);
 const isFd = p => Number.isInteger(p) && p >= -2147483648 && p <= 2147483647;
 function readPath(p, allowFd) {
  if (allowFd && isFd(p)) return p;
  if ((typeof p === 'string' && p.includes('\0')) || (p instanceof Uint8Array && Uint8Array.prototype.includes.call(p, 0))) {
   const display = require('./util-format.ts').inspectValue(p).replace(/\\\\|\\u0000/g, part => part === '\\u0000' ? '\\x00' : part);
   throw fail("The argument 'path' must be a string, Uint8Array, or URL without null bytes. Received " + display, 'ERR_INVALID_ARG_VALUE');
  }
  if (p instanceof Uint8Array && !Buffer.isBuffer(p)) p = view(p);
  if (isEmpty(p)) return p;
  return name(p);
 }
 function readFlags(o,label='flags'){
   const value=o?.flag;
   if(typeof value==='number'){
     if(!Number.isInteger(value))throw rangeError(label,'It must be an integer.',value);
     if(!isFd(value))throw rangeError(label,'It must be >= -2147483648 && <= 2147483647.',value);
   }
   return checkFlags(value);
 }
 function readAsync(p, o, target, flags) {
  if (isEmpty(p)) return Promise.reject(emptyPathError());
  if (typeof p === 'number' || target !== undefined || flags) return bufferedAsync(p, o, target, flags);
  return readFile(p, o);
 }
 fs.readFileSync=(p,input)=>{
   const o=readOptions(input);
   const target=o.buffer;
   const flags=isFd(p)?0:readFlags(input);
   p=readPath(p,true);
   if(isEmpty(p))throw emptyPathError();
   if(typeof p==='number'&&p<0)throw rangeError('fd','It must be >= 0 && <= 2147483647.',p);
   if(target!==undefined || flags)return bufferedSync(p,o,target,flags);
   return typeof p==='number'?output(readSyncBytes(p),o):readFileSync(p,o);
 };
 const checkFlush = (value) => {
    if (value === undefined || value === null || value === false) return false;
    if (value === true) return true;
    throw fail('The "options.flush" property must be of type boolean. Received ' + require('./argument-errors.ts').received(value));
  };

 // A flushed write owns its descriptor only when given a path. Validate and
 // gather before opening with truncation, and sync the same descriptor.
 function validateWrite(d,o,iterable=false){
   assertEncoding(o);
   if(typeof d!=='string'&&!ArrayBuffer.isView(d)&&
     !(iterable&&d&&(typeof d[Symbol.iterator]==='function'||typeof d[Symbol.asyncIterator]==='function')))
     throw fail('The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received '+require('./argument-errors.ts').received(d));
   return checkFlush(o?.flush);
 }
 function checkSize(bytes){
   if(bytes.length>MAX)throw Object.assign(Error('file budget'),{code:'EFBIG'});
 }
 // Select the fast path and the eventual open using the same flag value.
 // A getter or an asynchronous input iterator can mutate the options.
 function writeOptions(o,own){
   o=fileOptions(o);
   const result={__proto__:null,encoding:o.encoding,flush:o.flush,signal:o.signal};
   assertFileSignal(result.signal);
   if(own){result.flag=o.flag;result.mode=o.mode}
   return result;
 }
 function directPath(o){
   return o?.flag==null||['w','wx','a','ax'].includes(o.flag);
 }
 function writeSyncFile(p,d,o,append){
   const own=typeof p!=='number';
   o=writeOptions(o,own);
   const flush=validateWrite(d,o);
   if(!flush&&own&&directPath(o))return (append?appendFileSync:writeFileSync)(p,d,o);
   const bytes=toBytes(d,o);
   checkSize(bytes);
   const fd=own?openS(p,o?.flag??(append?'a':'w'),o?.mode):p;
   try{
     sync('writeFile',fd,[],bytes);
     if(flush)fs.fsyncSync(fd);
   }finally{if(own)fs.closeSync(fd)}
 }
 function submitWrite(fd,input,signal){
   return taskAsync("fs.fd.writeFile",[id(fd)],input,()=>abort(signal))
     .catch(error=>{throw badFd(error,"writeFile")});
 }
 // Reserve the descriptor before awaiting input. A later flush or close
 // must wait for this write even when an async iterable is still producing data.
 async function writeDescriptor(fd, data, options) {
   const signal = options?.signal;
   abort(signal);
   const immediate = !signal && (typeof data === "string" || ArrayBuffer.isView(data));
   const input = immediate ? toBytes(data, options) : async () => {
     const bytes = await gather(data, options);
     checkSize(bytes);
     return bytes;
   };
   if (immediate) checkSize(input);
   await submitWrite(fd,input,signal);
   abort(signal);
 }
 async function writeAsyncFile(p,d,o,append,callback){
   if(!callback)o=writeOptions(o,true);
   const flush=callback?o?.flush===true:validateWrite(d,o,true);
   if(callback && typeof p==='number'){
     await writeDescriptor(p,d,o);
     if(flush)await invoke(fs,'fsync',p);
     return;
   }
   if(!flush&&directPath(o))return (append?appendFile:writeFile)(p,d,o);
   // Resolve the provider name and mode now, but never open with truncation
   // until the entire payload passes the existing byte and abort checks.
   const request=openRequest(name(p),o?.flag??(append?'a':'w'),o?.mode);
   const bytes=await gather(d,o);
   checkSize(bytes);
   const signal=o?.signal;
   abort(signal);
   const fd=await submitOpen(request,signal);
   try{
     abort(signal);
     await submitWrite(fd,bytes,signal);
     if(flush)await invoke(fs,'fsync',fd);
     abort(signal);
   }finally{await releaseTemporary(fd)}
 }
 function writeCallback(p,d,o,cb,append){
   if(typeof o==='function'){cb=o;o=undefined}
   mustCallback(cb);
   o=writeOptions(o,typeof p!=='number');
   validateWrite(d,o);
   if(typeof p!=='number'){name(p);checkFlags(o?.flag??(append?'a':'w'))}
   wrapVoid(()=>writeAsyncFile(p,d,o,append,true),cb);
 }
 fs.writeFileSync=(p,d,o)=>writeSyncFile(p,d,o,false);
 fs.appendFileSync=(p,d,o)=>writeSyncFile(p,d,o,true);
 promises.readFile=async(p,input)=>{
   if(p instanceof FileHandle)return p.readFile(input);
   const o=readOptions(input);
   abort(o.signal);
   const flags=readFlags(input);
   return readAsync(readPath(p,false),o,o.buffer,flags);
 };
 promises.writeFile=(p,d,o)=>p instanceof FileHandle?p.writeFile(d,o):writeAsyncFile(p,d,o,false,false);
 promises.appendFile=(p,d,o)=>p instanceof FileHandle?p.appendFile(d,o):writeAsyncFile(p,d,o,true,false);
 fs.readFile=(p,input,cb)=>{
   if(typeof input==='function'){cb=input;input=undefined}
   mustCallback(cb);
   const o=readOptions(input);
   if(!isFd(p)){
     try{abort(o.signal)}catch(error){cb(error);return}
   }
   const flags=isFd(p)?0:readFlags(input,'options.flag');
   p=readPath(p,true);
   wrap(()=>readAsync(p,o,o.buffer,flags),cb);
 };
 fs.writeFile=(p,d,o,cb)=>writeCallback(p,d,o,cb,false);
 fs.appendFile=(p,d,o,cb)=>writeCallback(p,d,o,cb,true);
 // Stream adapters use the public callback hooks when replaced by the app.
 // Keep the direct Rust-owned buffer path for unmodified reads.
 const nativeRead=fs.read,nativeOpen=fs.open,nativeClose=fs.close;
 const ownedDescriptors=new WeakMap(),openings=new WeakMap();
 function streamEndpoint(owner){
   const fd=ownedDescriptors.get(owner);
   // An internally opened stream keeps the same provider and descriptor
   // through read/write, optional fsync and close. Public fd is descriptive.
   return fd===undefined?{io:owner.io,fd:owner.fd}:{io:fs,fd};
 }
 function startStream(owner,p,o,flags){
   const opening=streamHandle(owner,p,o,flags);
   openings.set(owner,opening);
   finishRequest(opening,()=>{},error=>owner.destroy(error));
   owner.opening=opening;
 }
 function invokeMethod(io,fn,...args){
   return new Promise((resolve,reject)=>{
     Reflect.apply(fn,io,[...args,(err,value)=>err?reject(err):resolve(value)]);
   });
 }
 function invoke(io,method,...args){
   return invokeMethod(io,io[method],...args);
 }
 async function openStream(owner,native){
   const io=native?fs:owner.io,open=io.open;
   if(!native||io!==fs||open!==nativeOpen){
     return invokeMethod(io,open,owner.path,owner.flags,owner.mode);
   }
   // Only a successful internal open earns a managed close. Neither public
   // stream.fd nor an application-supplied open callback proves ownership.
   const fd=await submitOpen(openRequest(native.path,native.flags,native.mode),native.signal);
   ownedDescriptors.set(owner,fd);
   return fd;
 }
 function streamOptions(input,reading){
   // Choose the descriptor or path from one snapshot. A second fd getter
   // must never redirect a caller-owned stream to an implicit 'w' open.
   // Node's copyObject includes inherited enumerable fd and flags.
   const source=fileOptions(input),o=Object.create(null);
   for(const key in source)o[key]=source[key];
   assertEncoding(o);
   assertFileSignal(o.signal);
   const {invalidType,moduleError}=require("./module-errors.ts");
   const fd=o.fd;
   if(o.windowsHandle!=null){
     if(fd!=null)throw moduleError('ERR_INCOMPATIBLE_OPTION_PAIR',
       'Option "windowsHandle" cannot be used in combination with option "fd"');
     throw moduleError('ERR_FEATURE_UNAVAILABLE_ON_PLATFORM',
       'The feature windowsHandle is unavailable on the current platform, which is being used to run Node.js');
   }
   if(fd!=null){
     if(typeof fd==='number'){
       if(!Number.isInteger(fd))throw rangeError('fd','It must be an integer.',fd);
       if(fd<0||fd>2147483647)throw rangeError('fd','It must be >= 0 && <= 2147483647.',fd);
     }else if(!(fd instanceof FileHandle)){
       throw invalidType('options.fd','number or an instance of FileHandle',fd);
     }else if(o.fs){
       throw Object.assign(Error('The FileHandle with fs method is not implemented'),{code:'ERR_METHOD_NOT_IMPLEMENTED'});
     }
   }
   if(!reading&&o.flush!=null&&typeof o.flush!=='boolean')throw invalidType('options.flush','boolean',o.flush);
   if(o.fs){
     const methods=[];
     if(fd==null)methods.push('open');
     if(reading)methods.push('read');
     else{
       if(o.fs.write||!o.fs.writev)methods.push('write');
       if(o.fs.writev)methods.push('writev');
     }
     if(o.autoClose!==false)methods.push('close');
     if(!reading&&o.flush!=null)methods.push('fsync');
     for(const method of methods){
       const fn=o.fs[method];
       if(typeof fn!=='function')throw invalidType('options.fs.'+method,'function',fn);
     }
   }
   return o;
 }
 function offset(n,field){
   if(typeof n!=='number')throw fail('Invalid '+field);
   if(!Number.isSafeInteger(n)||n<0)throw Object.assign(RangeError('Invalid '+field),{code:'ERR_OUT_OF_RANGE'});
   return n;
 }
 function streamHandle(owner,p,o,flags){
   const existing=o.fd,custom=o.fs;
   owner.options={autoClose:o.autoClose};
   owner.io=custom||fs;
   // O_RDONLY is zero. A WriteStream must never promote it to O_TRUNC.
   owner.flags=o.flags===undefined?flags:o.flags;
   owner.mode=o.mode??0o666;
   owner.start=o.start;
   if(existing!=null){
     owner.fd=existing instanceof FileHandle?attachStream(owner,existing):existing;
     return Promise.resolve();
   }
   // The native open runs on a later turn. A changed cwd, mutable Buffer,
   // or rewritten public stream.path must not redirect an accepted open.
   const url=typeof p==='object'&&p?.protocol==='file:';
   const path=!custom||url?name(p):undefined;
   owner.path=url?path:p;
   const native=custom?undefined:{path,flags:owner.flags,mode:owner.mode,signal:o.signal};
   return new Promise((resolve,reject)=>process.nextTick(()=>{
     if(owner.open!==readOpen&&owner.open!==writeOpen){
       // A legacy open override signals completion via emit(). Defer
       // publication of a failed open to destroy() so error listeners see
       // destroyed=true and a single error followed by close.
       const emit=owner.emit;
       const own=Object.hasOwn(owner,'emit');
       function restore(){if(own)owner.emit=emit;else delete owner.emit}
       owner.emit=function(event,...args){
         if(event==='error'){
           restore();
           reject(args[0]);
           return true;
         }
         if(event==='open'){
           restore();
           owner.fd=args[0];
           resolve();
         }
         return emit.call(this,event,...args);
       };
       try{owner.open()}catch(e){restore();reject(e)}
       return;
     }
     finishRequest(openStream(owner,native),fd=>{
       try{owner.fd=fd}catch(error){reject(error);return}
       resolve();owner.emit('open',fd);owner.emit('ready');
     },reject);
   }));
 }
 async function closeStream(owner){
   const handle=attached.get(owner);
   try{await openings.get(owner)}catch{if(!handle&&!ownedDescriptors.has(owner))return}
   const {io,fd}=handle?{}:streamEndpoint(owner);
   if(!handle&&fd==null)return;
   try{
     if(owner instanceof WriteStream&&owner.flush){
       if(handle)await handle.sync();
       else await invoke(io,'fsync',fd);
     }
   }finally{
     try{
       if(handle){
         // close() may already be waiting for this very stream.
         detachStream(owner,handle);
         await handle.close();
       }else{
         const close=io.close;
         if(io===fs&&close===nativeClose&&ownedDescriptors.has(owner)){
           ownedDescriptors.delete(owner);
           await releaseTemporary(fd);
         }else await invokeMethod(io,close,fd);
       }
     }finally{
       ownedDescriptors.delete(owner);
       owner.fd=null;
     }
   }
 }
 function readOpen(){process.emitWarning('ReadStream.prototype.open() is deprecated','DeprecationWarning','DEP0135')}
 function writeOpen(){process.emitWarning('WriteStream.prototype.open() is deprecated','DeprecationWarning','DEP0135')}
 function ReadStream(p,o={}){
     if(!(this instanceof ReadStream))return new ReadStream(p,o);
     o=streamOptions(o,true);
     Readable.call(this,{highWaterMark:o.highWaterMark??65536,autoDestroy:o.autoClose!==false,emitClose:o.emitClose!==false,encoding:o.encoding,signal:o.signal});
     this.fd=null;this.bytesRead=0;this.pos=o.start===undefined?undefined:offset(o.start,'start');
     this.end=o.end===undefined||o.end===Infinity?Infinity:offset(o.end,'end');
     if(this.end<this.pos)throw Object.assign(RangeError('The value of "start" is out of range. It must be <= "end" (here: '+this.end+'). Received '+this.pos),{code:'ERR_OUT_OF_RANGE'});
     startStream(this,p,o,'r');
 }
 Object.setPrototypeOf(ReadStream.prototype,Readable.prototype);
 const streamIO=new WeakMap();
 async function readChunk(stream,size){
   await openings.get(stream);
   if(stream.destroyed)return;
   const handle=attached.get(stream);
   // An omitted start limits this stream without seeking the descriptor.
   const count=Math.min(Math.max(size,1),65536,stream.end-(stream.pos??stream.bytesRead)+1);
   if(count<=0)return;
   const {io,fd}=handle?{}:streamEndpoint(stream);
   if(!handle&&io===fs&&fs.read===nativeRead){
     // The stream owns this Rust-backed buffer. No second copy is needed.
     const bytes=await call('read',fd,[count,pos(stream.pos)]);
     return Buffer.from(bytes.buffer,bytes.byteOffset,bytes.byteLength);
   }
   const target=Buffer.alloc(count);
   const {bytesRead,buffer}=handle ? await handle.read(target,0,count,stream.pos) :
     await new Promise((resolve,reject)=>{
       io.read(fd,target,0,count,stream.pos,(error,bytesRead,buffer=target)=>{
         if(error)reject(error);
         else resolve({bytesRead,buffer});
       });
     });
   if(!Number.isSafeInteger(bytesRead)||bytesRead<0||bytesRead>count)throw fail('invalid read count','EIO');
   if(!bytesRead)return;
   if(!ArrayBuffer.isView(buffer))throw fail('invalid read buffer','EIO');
   const data=view(buffer);
   if(bytesRead>data.length)throw fail('invalid read buffer','EIO');
   return data.length===bytesRead?data:Buffer.from(data.subarray(0,bytesRead));
 }
 ReadStream.prototype._read=function(size){
   if(this.destroyed||streamIO.has(this))return;
   const pending=readChunk(this,size);
   streamIO.set(this,pending);
   const failRead=error=>{
     if(this.autoClose)this.destroy(error);
     else this.emit('error',error);
   };
   finishRequest(pending,data=>{
     streamIO.delete(this);
     if(this.destroyed)return;
     try{
       if(!data?.length){this.push(null);return}
       this.bytesRead+=data.length;
       if(this.pos!==undefined)this.pos+=data.length;
       this.push(data);
     }catch(error){failRead(error)}
   },error=>{
     streamIO.delete(this);
     // Destruction observes this same operation and reports its error once.
     if(!this.destroyed)failRead(error);
   });
 };
 function destroyStream(error,done){
   // The descriptor may be owned by a custom fs provider. Never close it
   // until its outstanding read or write settles, even after cancellation.
   const pending=streamIO.get(this);
   const closing=Promise.resolve().then(()=>pending??openings.get(this)).catch(ioError=>{error||=ioError})
     .then(()=>closeStream(this));
   finishRequest(closing,()=>done(error),closeError=>done(error||closeError));
 }
 ReadStream.prototype._destroy=destroyStream;
 ReadStream.prototype.close=function(callback){
   if(typeof callback==='function')finished(this,callback);
   this.destroy();
 };
 function WriteStream(p,o={}){
     if(!(this instanceof WriteStream))return new WriteStream(p,o);
     o=streamOptions(o,false);
     Writable.call(this,{highWaterMark:o.highWaterMark??65536,autoDestroy:o.autoClose!==false,emitClose:o.emitClose!==false,defaultEncoding:o.encoding,signal:o.signal});
     this.fd=null;this.bytesWritten=0;this.flush=o.flush??false;
     this.pos=o.start===undefined?undefined:offset(o.start,'start');
     this.position=this.pos??null;
     startStream(this,p,o,'w');
 }
 Object.setPrototypeOf(WriteStream.prototype,Writable.prototype);
 async function writeChunks(owner,input,vector){
   const views=vector?input.map(item=>item.chunk):input;
   return writeStreamChunks(owner,views,MAX,async()=>{
     await openings.get(owner);
     const handle=attached.get(owner);
     const {io,fd}=handle?{}:streamEndpoint(owner);
     const useVector=handle?vector:(vector&&io.writev)||!io.write;
     if(useVector){
       return {method:'writev',write:async(batch,position)=>handle?
         (await handle.writev(batch,position)).bytesWritten:
         invoke(io,'writev',fd,batch,position)};
     }
     return {method:'write',write:async(chunk,position)=>handle?
       (await handle.write(chunk,0,chunk.length,position)).bytesWritten:
       invoke(io,'write',fd,chunk,0,chunk.length,position)};
   });
 }
 function beginWrite(owner,chunks,vector,cb){
   const pending=writeChunks(owner,chunks,vector);
   streamIO.set(owner,pending);
   finishRequest(pending,()=>{
     streamIO.delete(owner);
     cb();
   },error=>{
     streamIO.delete(owner);
     cb(error);
   });
 }
 WriteStream.prototype._write=function(chunk,encoding,cb){
   beginWrite(this,[chunk],false,cb);
 };
 WriteStream.prototype._writev=function(batch,cb){
   beginWrite(this,batch,true,cb);
 };
 ReadStream.prototype.open=readOpen;
 WriteStream.prototype.open=writeOpen;
 WriteStream.prototype._final=function(cb){finishRequest(openings.get(this),()=>cb(),cb)};
 WriteStream.prototype._destroy=destroyStream;
 function endWriteStream(owner){
   if(owner.destroyed)return;
   // autoDestroy covers both finish and a write failing after end().
   // A previously failed non-auto-closing stream will never emit finish.
   owner.autoClose=true;
   if(owner.writableFinished||owner.errored)owner.destroy();
   else if(!owner.writableEnded)owner.end();
 }
 WriteStream.prototype.close=function(cb){
   if(this.closed){if(cb)process.nextTick(cb);return}
   if(cb)this.once('close',cb);
   endWriteStream(this);
 };
 for(const [Class,key] of [[ReadStream,'_readableState'],[WriteStream,'_writableState']]){
   Object.defineProperties(Class.prototype,{
     pending:{configurable:true,get(){return this.fd===null}},
     autoClose:{get(){
       if(!this[key])throw fail('Expected a file stream','ERR_INVALID_THIS');
       return this[key].autoDestroy;
     },set(value){
       if(!this[key])throw fail('Expected a file stream','ERR_INVALID_THIS');
       this.options.autoClose=this[key].autoDestroy=!!value;
     }},
   });
 }
 WriteStream.prototype.destroySoon=WriteStream.prototype.end;
 Object.assign(fs,{ReadStream,WriteStream,createReadStream:function(p,o){return new ReadStream(p,o)},createWriteStream:function(p,o){return new WriteStream(p,o)}});
}
module.exports=install;
