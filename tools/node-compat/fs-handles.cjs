// Node-shaped descriptor operations over opaque native generation-owned IDs.
// JS only manages argument normalization and stream backpressure.
const {Buffer}=require('buffer');
const {Readable,Writable}=require('stream');
const {taskSync,taskAsync}=require('./bridge.cjs');
const {ownership,permissions,descriptor,timestamp,creationMode,lengthOption}=require('./fs-metadata.ts');
const {assertEncoding}=require('./fs-directory.ts');
const {validateOffsetLengthRead,validateOffsetLengthWrite}=require('./fs-range.cjs');
const MAX=8*1024*1024;
const fail=(message,code='ERR_INVALID_ARG_TYPE')=>Object.assign(TypeError(message),{code});
const mode=(v,def=0o666)=>v===undefined||v===null?def:permissions(v);
const {stringToFlags:checkFlags}=require('./fs-flags.ts');
const rangeError=(name,suffix,received)=>Object.assign(RangeError('The value of "'+name+'" is out of range. '+suffix+' Received '+received),{code:'ERR_OUT_OF_RANGE'});
const pos=v=>v===undefined||v===null||v===-1?null:(Number.isSafeInteger(v)&&v>=0?v:(()=>{throw fail('invalid file position','ERR_OUT_OF_RANGE')})());
function readPosition(value){
 if(value==null||value===-1||value===-1n)return null;
 if(typeof value!=='number'&&typeof value!=='bigint')throw fail('The "position" argument must be of type bigint or integer. Received '+require('./argument-errors.ts').received(value));
 // The native provider carries file offsets as exact JSON integers.
 if(typeof value==='number'&&!Number.isInteger(value))throw rangeError('position','It must be an integer.',value);
 if(value<0||value>Number.MAX_SAFE_INTEGER)throw rangeError('position','It must be >= -1 && <= '+Number.MAX_SAFE_INTEGER+'.',value);
 return Number(value);
}
const id=v=>{if(typeof v!=='number')throw fail('The "fd" argument must be of type number. Received '+require('./argument-errors.ts').received(v));if(!Number.isSafeInteger(v)||(v<3&&v!==1))throw fail('invalid file descriptor','EBADF');return v};
const view=v=>{if(!ArrayBuffer.isView(v))throw fail('The "buffer" argument must be a Buffer or ArrayBufferView');return Buffer.from(v.buffer,v.byteOffset,v.byteLength)};
const mustCallback=cb=>{if(typeof cb!=='function')throw fail('callback required');return cb};
const wrap=(start,cb,unpack)=>{mustCallback(cb);start().then(v=>unpack?cb(null,...unpack(v)):cb(null,v),e=>cb(e))};
const wrapVoid=(start,cb)=>{mustCallback(cb);start().then(()=>cb(null),e=>cb(e))};
function checkRange(b,offset,length){
 if(!Number.isSafeInteger(offset)||!Number.isSafeInteger(length)||offset<0||length<0||offset>b.length||length>b.length-offset||length>MAX)throw fail('invalid buffer range','ERR_OUT_OF_RANGE');
}
function readArgs(buffer,offset,length,position){
 if(buffer&&typeof buffer==='object'&&!ArrayBuffer.isView(buffer)){const o=buffer;buffer=o.buffer===undefined?Buffer.alloc(16384):o.buffer===null?o:o.buffer;offset=o.offset;length=o.length;position=o.position}
 else if(offset&&typeof offset==='object'){const o=offset;offset=o.offset;length=o.length;position=o.position}
 if(!ArrayBuffer.isView(buffer))throw fail('The "buffer" argument must be an instance of Buffer, TypedArray, or DataView. Received '+require('./argument-errors.ts').received(buffer));
 const bytes=view(buffer);
 offset??=0;
 if(typeof offset!=='number')throw fail('The "offset" argument must be of type number. Received '+require('./argument-errors.ts').received(offset));
 if(!Number.isInteger(offset))throw rangeError('offset','It must be an integer.',offset);
 if(offset<0||offset>Number.MAX_SAFE_INTEGER)throw rangeError('offset','It must be >= 0 && <= '+Number.MAX_SAFE_INTEGER+'.',offset);
 length=Number(length??bytes.length-offset);
 if(!Number.isInteger(length))throw rangeError('length','It must be an integer.',length);
 if(length<0)throw rangeError('length','It must be >= 0.',length);
 if(!bytes.length&&length>0)throw fail("The argument 'buffer' is empty and cannot be written. Received "+require('util').inspect(buffer),'ERR_INVALID_ARG_VALUE');
 validateOffsetLengthRead(offset,length,bytes.length);
 if(length>MAX)throw rangeError('length','It must be <= '+Math.min(MAX,Math.max(bytes.length-offset,0))+'.',length);
 return {buffer,bytes,offset,length,position:readPosition(position)};
}
function writeArgs(data,offset,length,position){
 if(typeof data==='string'){
  if(typeof offset==='string')offset=undefined;
  if(typeof length==='string'&&length.toLowerCase()==='hex'&&data.length%2)
    throw fail("The argument 'encoding' is invalid for data of length "+data.length+". Received '"+length+"'",'ERR_INVALID_ARG_VALUE');
  const bytes=Buffer.from(data,typeof length==='string'?length:'utf8');checkRange(bytes,0,bytes.length);return {buffer:data,bytes,position:pos(offset)}}
 if(offset&&typeof offset==='object'){const o=offset;offset=o.offset;length=o.length;position=o.position}
 if(!ArrayBuffer.isView(data))throw fail('The "buffer" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received '+require('./argument-errors.ts').received(data));
 const bytes=view(data);
 if(offset===undefined||offset===null)offset=0;
 else if(typeof offset!=='number')throw fail('The "offset" argument must be of type number. Received '+require('./argument-errors.ts').received(offset));
 else if(!Number.isInteger(offset))throw rangeError('offset','It must be an integer.',offset);
 else if(offset<0||offset>Number.MAX_SAFE_INTEGER)throw rangeError('offset','It must be >= 0 && <= '+Number.MAX_SAFE_INTEGER+'.',offset);
 if(typeof length!=='number')length=bytes.length-offset;
 validateOffsetLengthWrite(offset,length,bytes.length);
 checkRange(bytes,offset,length);
 return {buffer:data,bytes:bytes.subarray(offset,offset+length),position:pos(position)};
}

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
function call(op,fd,args=[],bytes){return taskAsync('fs.fd.'+op,[id(fd),...args],bytes).catch(e=>{throw badFd(e,op)})}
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
   call('stat',fd).then(record).then(v=>req.oncomplete(null,v),e=>req.oncomplete(e));
   return req;
 }};
 Object.defineProperty(fs,Symbol.for('cavetto.fs.binding'),{value:binding});
 // The realm has virtual standard streams. Never query host fd 0/1/2.
 function standardStats(fd){
   if(fd!==0&&fd!==1&&fd!==2)return;
   return new Stats(0,fd===0?0o010400:0o010200,1,0,0,0,4096,fd+1);
 }
 function openS(p,flags='r',m){p=name(p);try{return taskSync('fs.fd.open',[p,checkFlags(flags),creationMode(mode(m),0o666)])}catch(e){throw decorate(e,'open',p)}}
 async function openA(p,flags='r',m){p=name(p);try{return await taskAsync('fs.fd.open',[p,checkFlags(flags),creationMode(mode(m),0o666)])}catch(e){throw decorate(e,'open',p)}}
 function readS(fd,r){const data=sync('read',fd,[r.length,r.position]);r.bytes.set(data,r.offset);return data.length}
 async function readA(fd,r){const data=await call('read',fd,[r.length,r.position]);r.bytes.set(data,r.offset);return {bytesRead:data.length,buffer:r.buffer}}
 function writeS(fd,r){return sync('write',fd,[r.position],r.bytes)}
 async function writeA(fd,r){return {bytesWritten:await call('write',fd,[r.position],r.bytes),buffer:r.buffer}}
 function readvBuf(buffers){
  const error=()=>fail('The "buffers" argument must be an ArrayBufferView[]. Received '+require('./argument-errors.ts').received(buffers));
  if(!Array.isArray(buffers))throw error();
  const length=buffers.length;
  const views=new Array(length);
  let total=0;
  for(let i=0;i<length;i++){
   if(!(i in buffers))throw error();
   const b=buffers[i];
   if(!ArrayBuffer.isView(b))throw error();
   views[i]=view(b);
   total+=views[i].length;
  }
  if(total>MAX)throw fail('vector byte budget','ERR_OUT_OF_RANGE');
  return {views,length:total};
 }
 function scatter(data,views){
  let n=0;
  for(const b of views){
   if(n>=data.length)break;
   const k=Math.min(b.length,data.length-n);
   b.set(data.subarray(n,n+k));
   n+=k;
  }
  return n;
 }
 function readvS(fd,buffers,position){
  const {views,length}=readvBuf(buffers);
  return scatter(sync('read',fd,[length,pos(typeof position==='number'?position:null)]),views);
 }
 function readvA(fd,buffers,position,vector){
  const {views,length}=vector??readvBuf(buffers);
  return call('read',fd,[length,pos(typeof position==='number'?position:null)]).then(data=>({bytesRead:scatter(data,views),buffers}));
 }
 function writevBytes(buffers){const {views,length}=readvBuf(buffers);return Buffer.concat(views,length)}
 function writevS(fd,buffers,position){return sync('write',fd,[pos(position)],writevBytes(buffers))}
 async function writevA(fd,buffers,position){return {bytesWritten:await call('write',fd,[pos(position)],writevBytes(buffers)),buffers}}
 function readFailure(e){throw e.code==='EISDIR'?decorate(e,'read'):e}
 function readSyncBytes(fd){
   try{return sync('readFile',fd)}catch(e){return readFailure(e)}
 }
 function readBytes(fd){return call('readFile',fd).catch(readFailure)}
 function fileSize(stats){return (stats[1]&0o170000)===0o100000?stats[8]:0}
 function readBuffer(o){
  const x=o?.buffer;
  if(x===undefined||typeof x==='function'||ArrayBuffer.isView(x))return x;
  throw fail('The "options.buffer" property must be of type function or an instance of Buffer, TypedArray, or DataView. Received '+require('./argument-errors.ts').received(x))
 }
 function destination(x,size){
  const factory=typeof x==='function';
  const v=factory?x(size):x;
  if(!ArrayBuffer.isView(v))throw fail('The "'+(factory?'options.buffer()':'options.buffer')+'" property must be an instance of Buffer, TypedArray, or DataView. Received '+require('./argument-errors.ts').received(v));
  if(v.byteLength<size)throw fail("The property 'options.buffer"+(factory?'()':'')+".byteLength' is smaller than the file size of "+size+" bytes. Received "+v.byteLength,'ERR_INVALID_ARG_VALUE');
  return view(v);
 }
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
  abort(o?.signal);
  let fd;
  if(own){try{fd=await openA(p,flags)}catch(e){throw readOpenError(e,flags)}}
  else fd=id(p);
  try{
   abort(o?.signal);
   if(x===undefined){
    const data=await readBytes(fd);
    abort(o?.signal);
    return output(data,o);
   }
   const size=await new Promise((resolve,reject)=>binding.fstat(fd,false,{oncomplete(err,stats){if(err)reject(err);else resolve(fileSize(stats))}}));
   abort(o?.signal);
   const target=destination(x,size);
   abort(o?.signal);
   const data=await readBytes(fd);
   abort(o?.signal);
   return finishRead(target,data,o);
  }finally{if(own)await call('close',fd)}
 }
 const attached=new WeakSet();
 class FileHandle extends require('events').EventEmitter{
   #fd;#closePromise;#pending=0;#finishClose;
   static { require("./file-transfer.ts").registerFiles({
     fd(value) {
       if (!value || typeof value !== "object" || !(#fd in value)) return undefined;
       if (value.#fd < 0 || value.#pending > 0 || value.#closePromise !== undefined || attached.has(value)) return -1;
       return value.#fd;
     },
     move(value) {
       const moved = new FileHandle(value.#fd);
       collectedFiles.unregister(value);
       value.#fd = -1;
       return moved;
     },
   }); }
   constructor(fd){
     super();
     this.#fd=id(fd);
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
   write(data,offset,length,position){return this.#run('write',fd=>writeA(fd,writeArgs(data,offset,length,position)))}
   readv(buffers,p){return this.#run('readv',fd=>readvA(fd,buffers,p))}
   writev(buffers,p){return this.#run('writev',fd=>writevA(fd,buffers,p))}
   chown(uid,gid){return this.#run('fchown',async fd=>{await call('chown',fd,ownership(uid,gid))})}
   chmod(mode){return this.#run('fchmod',async fd=>{await call('chmod',fd,[permissions(mode)])})}
   utimes(at,mt){return this.#run('futimes',async fd=>{await call('utimes',fd,[timestamp(at),timestamp(mt)])})}
   stat(o){
     if(!this||typeof this!=='object'||!(#fd in this))return Promise.reject(Object.assign(
       Error('handle must be an instance of FileHandle'),{code:'ERR_INTERNAL_ASSERTION'}));
     return this.#run('fstat',async fd=>Stats.fromMetadata(await call('stat',fd,[o?.bigint===true]),o))}
   truncate(length=0){return this.#run('ftruncate',async fd=>{await call('truncate',fd,[lengthOption(length)])})}
   sync(){return this.#run('fsync',async fd=>{await call('sync',fd)})}
   datasync(){return this.#run('fdatasync',async fd=>{await call('datasync',fd)})}
   readFile(o){return this.#run('readFile',async fd=>{
     assertEncoding(o);
     const target=readBuffer(o);
     if(target!==undefined)return bufferedAsync(fd,o,target);
     abort(o?.signal);const b=await readBytes(fd);abort(o?.signal);return output(b,o)})}
   writeFile(d,o){return this.#run('writeFile',fd=>writeDescriptor(fd,d,o))}
   appendFile(d,o){return this.writeFile(d,o)} // Same descriptor flags/cursor as Node.
   [Symbol.asyncDispose]() {return this.close()}
   close(){
     if(this.#fd<0)return Promise.resolve();
     if(this.#closePromise)return this.#closePromise;
     collectedFiles.unregister(this);
     const fd=this.#fd;
     this.#closePromise=new Promise((resolve,reject)=>{
       this.#finishClose=()=>{
         this.#finishClose=undefined;
         this.#fd=-1;
         call('close',fd).then(()=>resolve(),reject);
       };
       if(this.#pending===0)this.#finishClose();
     });
     this.emit(closing);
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
     id(fd);
     if(typeof buffer==='function'){cb=buffer;buffer=Buffer.alloc(16384)}
     else if(typeof offset==='function'){cb=offset;offset=undefined;buffer??=Buffer.alloc(16384)}
     else if(typeof length==='function'){cb=length;length=undefined}
     else if(arguments.length===5&&typeof position==='function'){cb=position;position=undefined}
     wrap(()=>readA(fd,readArgs(buffer,offset,length,position)),cb,r=>[r.bytesRead,r.buffer]);
   },
   writeSync(fd,data,offset,length,position){return writeS(fd,writeArgs(data,offset,length,position))},
   write(fd,data,offset,length,position,cb){
     id(fd);
     if(typeof offset==='function'){cb=offset;offset=undefined}
     else if(typeof length==='function'){cb=length;length=undefined}
     else if(typeof position==='function'){cb=position;position=undefined}
     wrap(()=>writeA(fd,writeArgs(data,offset,length,position)),cb,r=>[r.bytesWritten,r.buffer]);
   },
   readvSync:readvS,writevSync:writevS,
   readv(fd,buffers,p,cb){
     descriptor(fd);
     const vector=readvBuf(buffers);
     cb=cb||p;
     if(typeof cb!=='function')throw fail('The "cb" argument must be of type function. Received '+require('./argument-errors.ts').received(cb));
     readvA(fd,buffers,p,vector).then(r=>cb(null,r.bytesRead,buffers),e=>cb(e,0,buffers));
   },
   writev(fd,buffers,p,cb){if(typeof p==='function'){cb=p;p=null}const bytes=writevBytes(buffers);wrap(()=>call('write',fd,[pos(p)],bytes),cb,n=>[n,buffers])},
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
   fstatSync(fd,o){return Stats.fromMetadata(standardStats(fd)??sync('stat',fd,[o?.bigint===true]),o)},
   fstat(fd,o,cb){
     if(typeof o==='function')cb=o;
     const standard=standardStats(fd);
     if(!standard)id(fd);
     wrap(()=> (standard?Promise.resolve(standard):call('stat',fd,[o?.bigint===true])).then(m=>Stats.fromMetadata(m,o)),cb);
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
 promises.open=async(p,flags='r',m)=>new FileHandle(await openA(p,flags,m));
 const readFileSync=fs.readFileSync,writeFileSync=fs.writeFileSync,appendFileSync=fs.appendFileSync;
 const readFile=promises.readFile,writeFile=promises.writeFile,appendFile=promises.appendFile;
 const dataBytes=(d,o)=>typeof d==='string'?Buffer.from(d,typeof o==='string'?o:o?.encoding||'utf8'):view(d);
 const emptyPathError=()=>Object.assign(Error("ENOENT: no such file or directory, open ''"),{errno:-2,code:'ENOENT',syscall:'open',path:''});
 const isEmpty = p => p === '' || (Buffer.isBuffer(p) && p.length === 0);
 const isFd = p => Number.isInteger(p) && p >= -2147483648 && p <= 2147483647;
 function readPath(p, allowFd) {
  if (allowFd && isFd(p)) return p;
  if ((typeof p === 'string' && p.includes('\0')) || (p instanceof Uint8Array && Uint8Array.prototype.includes.call(p, 0))) {
   const display = require('./util-format.ts').inspectValue(p).replace(/\\\\|\\u0000/g, part => part === '\\u0000' ? '\\x00' : part);
   throw fail("The argument 'path' must be a string, Uint8Array, or URL without null bytes. Received " + display, 'ERR_INVALID_ARG_VALUE');
  }
  if (p instanceof Uint8Array && !Buffer.isBuffer(p)) p = Buffer.from(p.buffer, p.byteOffset, p.byteLength);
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
  if (target !== undefined || flags) return bufferedAsync(p, o, target, flags);
  return typeof p === 'number' ? readBytes(p).then(v => output(v, o)) : readFile(p, o);
 }
 fs.readFileSync=(p,o)=>{
   assertEncoding(o);
   const target=readBuffer(o);
   const flags=isFd(p)?0:readFlags(o);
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
 function directPath(o){
   return o?.flag==null||['w','wx','a','ax'].includes(o.flag);
 }
 function writeSyncFile(p,d,o,append){
   const flush=validateWrite(d,o);
   const own=typeof p!=='number';
   if(!flush&&own&&directPath(o))return (append?appendFileSync:writeFileSync)(p,d,o);
   const bytes=dataBytes(d,o);
   checkSize(bytes);
   const fd=own?openS(p,o?.flag??(append?'a':'w'),o?.mode):p;
   try{
     sync('writeFile',fd,[],bytes);
     if(flush)fs.fsyncSync(fd);
   }finally{if(own)fs.closeSync(fd)}
 }
 // Reserve the descriptor before awaiting input. A later flush or close
 // must wait for this write even when an async iterable is still producing data.
 async function writeDescriptor(fd, data, options) {
   const signal = options?.signal;
   abort(signal);
   const immediate = !signal && (typeof data === "string" || ArrayBuffer.isView(data));
   const input = immediate ? dataBytes(data, options) : async () => {
     const bytes = await gather(data, options);
     checkSize(bytes);
     return bytes;
   };
   if (immediate) checkSize(input);
   await taskAsync("fs.fd.writeFile", [id(fd)], input, () => abort(signal))
     .catch(error => { throw badFd(error, "writeFile"); });
   abort(signal);
 }
 async function writeAsyncFile(p,d,o,append,callback){
   const flush=callback?o?.flush===true:validateWrite(d,o,true);
   if(callback && typeof p==='number'){
     await writeDescriptor(p,d,o);
     if(flush)await invoke(fs,'fsync',p);
     return;
   }
   if(!flush&&directPath(o))return (append?appendFile:writeFile)(p,d,o);
   const bytes=await gather(d,o);
   checkSize(bytes);
   abort(o?.signal);
   const fd=await openA(p,o?.flag??(append?'a':'w'),o?.mode);
   try{
     await call('writeFile',fd,[],bytes);
     if(flush)await invoke(fs,'fsync',fd);
     abort(o?.signal);
   }finally{await call('close',fd)}
 }
 function writeCallback(p,d,o,cb,append){
   if(typeof o==='function'){cb=o;o=undefined}
   mustCallback(cb);
   validateWrite(d,o);
   if(typeof p!=='number'){name(p);checkFlags(o?.flag??(append?'a':'w'))}
   wrapVoid(()=>writeAsyncFile(p,d,o,append,true),cb);
 }
 fs.writeFileSync=(p,d,o)=>writeSyncFile(p,d,o,false);
 fs.appendFileSync=(p,d,o)=>writeSyncFile(p,d,o,true);
 promises.readFile=async(p,o)=>{
   if(p instanceof FileHandle)return p.readFile(o);
   assertEncoding(o);
   const target=readBuffer(o);
   abort(o?.signal);
   return readAsync(readPath(p,false),o,target,readFlags(o));
 };
 promises.writeFile=(p,d,o)=>p instanceof FileHandle?p.writeFile(d,o):writeAsyncFile(p,d,o,false,false);
 promises.appendFile=(p,d,o)=>p instanceof FileHandle?p.appendFile(d,o):writeAsyncFile(p,d,o,true,false);
 fs.readFile=(p,o,cb)=>{
   if(typeof o==='function'){cb=o;o=undefined}
   assertEncoding(o);
   const target=readBuffer(o);
   mustCallback(cb);
   if(!isFd(p)){
     try{abort(o?.signal)}catch(error){cb(error);return}
   }
   const flags=isFd(p)?0:readFlags(o,'options.flag');
   p=readPath(p,true);
   wrap(()=>readAsync(p,o,target,flags),cb);
 };
 fs.writeFile=(p,d,o,cb)=>writeCallback(p,d,o,cb,false);
 fs.appendFile=(p,d,o,cb)=>writeCallback(p,d,o,cb,true);
 // Stream adapters use the public callback hooks when replaced by the app.
 // Keep the direct Rust-owned buffer path for unmodified reads.
 const nativeRead=fs.read;
 const closing=Symbol('file handle closing');
 function invoke(io,method,...args){
   return new Promise((resolve,reject)=>io[method](...args,(err,value)=>err?reject(err):resolve(value)));
 }
 function streamOptions(o,reading){
   if(o==null)o={};
   if(typeof o==='string')o={encoding:o};
   if(typeof o!=='object')throw fail('Expected stream options');
   assertEncoding(o);
   if(o.signal!==undefined&&!(o.signal instanceof AbortSignal))throw fail('Invalid signal');
   if(!reading&&o.flush!=null&&typeof o.flush!=='boolean')throw fail('Invalid flush');
   const {invalidType}=require("./module-errors.ts");
   const fd=o.fd;
   if(fd!==undefined&&fd!==null){
    const valid=typeof fd==='number'||fd instanceof FileHandle;
    if(!valid)throw invalidType('options.fd','number or an instance of FileHandle',fd);
    if(typeof fd==='number'){
      if(!Number.isInteger(fd))throw rangeError('fd','It must be an integer.',fd);
      if(fd<0||fd>2147483647)throw rangeError('fd','It must be >= 0 && <= 2147483647.',fd);
    }
   }
   if(o.fs){
     const methods=reading?['read']:typeof o.fs.writev==='function'?[]:['write'];
     if(o.fd==null)methods.push('open');
     if(o.autoClose!==false)methods.push('close');
     if(o.flush)methods.push('fsync');
     if(!reading&&o.fs.writev!=null)methods.push('writev');
     for(const method of methods)if(typeof o.fs[method]!=='function')throw invalidType('options.fs.'+method,'function',o.fs[method]);
   }
   return o;
 }
 function offset(n,field){
   if(typeof n!=='number')throw fail('Invalid '+field);
   if(!Number.isSafeInteger(n)||n<0)throw Object.assign(RangeError('Invalid '+field),{code:'ERR_OUT_OF_RANGE'});
   return n;
 }
 function streamHandle(owner,p,o,flags){
   const existing=o.fd;
   owner.options={autoClose:o.autoClose,flush:o.flush};
   owner.io=o.fs||fs;
   owner.flags=o.flags||flags;
   owner.mode=o.mode??0o666;
   owner.start=o.start;
   if(existing!=null){
     owner.fd=existing instanceof FileHandle?existing.fd:existing;
     if(existing instanceof FileHandle){
       if(o.fs)throw Object.assign(Error('The FileHandle with fs method is not implemented'),{code:'ERR_METHOD_NOT_IMPLEMENTED'});
       owner.handle=existing;
       attached.add(existing);
       existing.once(closing,()=>owner.destroy());
     }
     return Promise.resolve(owner.handle);
   }
   owner.path=typeof p==='object'&&p?.protocol==='file:'?name(p):p;
   if(!o.fs)name(p);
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
     invoke(owner.io,'open',owner.path,owner.flags,owner.mode).then(fd=>{
       owner.fd=fd;resolve();owner.emit('open',fd);owner.emit('ready');
     },reject);
   }));
 }
 async function closeStream(owner,o){
   try{await owner.opening}catch{return}
   if(owner.fd==null)return;
   try{
     if(o.flush){
       if(owner.handle)await owner.handle.sync();
       else await invoke(owner.io,'fsync',owner.fd);
     }
   }finally{
     try{
       if(owner.handle)await owner.handle.close();
       else await invoke(owner.io,'close',owner.fd);
     }finally{owner.fd=null}
   }
 }
 function readOpen(){process.emitWarning('ReadStream.prototype.open() is deprecated','DeprecationWarning','DEP0135')}
 function writeOpen(){process.emitWarning('WriteStream.prototype.open() is deprecated','DeprecationWarning','DEP0135')}
 function ReadStream(p,o={}){
     if(!(this instanceof ReadStream))return new ReadStream(p,o);
     o=streamOptions(o,true);
     Readable.call(this,{highWaterMark:o.highWaterMark??65536,autoDestroy:o.autoClose!==false,emitClose:o.emitClose!==false,encoding:o.encoding,signal:o.signal});
     this.fd=null;this.bytesRead=0;this.position=o.start===undefined?null:offset(o.start,'start');
     this.end=o.end===undefined||o.end===Infinity?Infinity:offset(o.end,'end');
     if(this.end<this.position)throw Object.assign(RangeError('The value of "start" is out of range. It must be <= "end" (here: '+this.end+'). Received '+this.position),{code:'ERR_OUT_OF_RANGE'});
     this.opening=streamHandle(this,p,o,'r');this.opening.catch(e=>this.destroy(e));
 }
 Object.setPrototypeOf(ReadStream.prototype,Readable.prototype);
 ReadStream.prototype._read=function(size){
     if(this.reading)return;this.reading=true;
     (async()=>{const h=await this.opening;if(this.destroyed)return;
       let count=Math.min(Math.max(size,1),65536);
       // An omitted start limits this stream without seeking the descriptor.
       count=Math.min(count,this.end-(this.position??this.bytesRead)+1);
       if(count<=0){this.reading=false;this.push(null);return}
       // The stream owns its output; unlike fs.read(callerBuffer), it can
       // consume the Rust-owned external ArrayBuffer without a second copy.
       let data;
       if(h){
         const buffer=Buffer.alloc(count);
         const {bytesRead}=await h.read(buffer,0,count,this.position);
         data=buffer.subarray(0,bytesRead);
       }
       else if(this.io===fs&&fs.read===nativeRead){
         const bytes=await call('read',this.fd,[count,pos(this.position)]);
         data=Buffer.from(bytes.buffer,bytes.byteOffset,bytes.byteLength);
       }
       else{
         const buffer=Buffer.alloc(count);
         const n=await invoke(this.io,'read',this.fd,buffer,0,count,this.position);
         data=buffer.subarray(0,n);
       }
       const bytesRead=data.length;
       this.reading=false;if(this.destroyed)return;
       if(!bytesRead){this.push(null);return}
       this.bytesRead+=bytesRead;if(this.position!==null)this.position+=bytesRead;
       this.push(data);
     })().catch(e=>{this.reading=false;if(this.autoClose)this.destroy(e);else this.emit("error",e)});
 };
 ReadStream.prototype._destroy=function(e,cb){closeStream(this,this.options).then(()=>cb(e),err=>cb(e||err))};
 ReadStream.prototype.close=function(cb){if(cb)this.once('close',cb);this.options.autoClose=true;this.destroy()};
 function WriteStream(p,o={}){
     if(!(this instanceof WriteStream))return new WriteStream(p,o);
     o=streamOptions(o,false);
     Writable.call(this,{highWaterMark:o.highWaterMark??65536,autoDestroy:o.autoClose!==false,emitClose:o.emitClose!==false,defaultEncoding:o.encoding,signal:o.signal});
     this.fd=null;this.bytesWritten=0;this.position=o.start===undefined?null:offset(o.start,'start');
     this.opening=streamHandle(this,p,o,'w');this.opening.catch(e=>this.destroy(e));
 }
 Object.setPrototypeOf(WriteStream.prototype,Writable.prototype);
 async function writeChunks(owner,chunks,vector){
   const handle=await owner.opening;
   const io=owner.io;
   let index=0;
   while(index<chunks.length){
     if(owner.destroyed)throw fail('stream destroyed','ABORT_ERR');
     const chunk=chunks[index],size=Math.min(MAX,chunk.length);
     let requested=size;
     let written;
     if(handle)written=(await handle.write(chunk,0,size,owner.position)).bytesWritten;
     else if((vector&&io.writev)||!io.write){
       const batch=[];
       let left=MAX;
       for(let i=index;i<chunks.length;i++){
         const piece=chunks[i].subarray(0,left);
         batch.push(piece);
         left-=piece.length;
         if(left<=0)break;
       }
       requested=MAX-left;
       written=await invoke(io,'writev',owner.fd,batch,owner.position);
     }else written=await invoke(io,'write',owner.fd,chunk,0,size,owner.position);
     if(!Number.isSafeInteger(written)||written<=0||written>requested)throw fail('invalid write count','EIO');
     owner.bytesWritten+=written;
     if(owner.position!==null)owner.position+=written;
     while(index<chunks.length&&written>=chunks[index].length)written-=chunks[index++].length;
     if(written&&index<chunks.length)chunks[index]=chunks[index].subarray(written);
   }
 }
 WriteStream.prototype._write=function(chunk,encoding,cb){
   writeChunks(this,chunk.length?[chunk]:[],false).then(()=>cb(),cb);
 };
 WriteStream.prototype._writev=function(batch,cb){
   writeChunks(this,batch.map(item=>item.chunk).filter(buf=>buf.length),true).then(()=>cb(),cb);
 };
 ReadStream.prototype.open=readOpen;
 WriteStream.prototype.open=writeOpen;
 WriteStream.prototype._final=function(cb){this.opening.then(()=>cb(),cb)};
 WriteStream.prototype._destroy=function(e,cb){closeStream(this,this.options).then(()=>cb(e),err=>cb(e||err))};
 WriteStream.prototype.close=function(cb){if(this.closed){if(cb)process.nextTick(cb);return}if(cb)this.once('close',cb);this.options.autoClose=true;if(this.writableFinished)this.destroy();else{this.once('finish',()=>this.destroy());this.end()}};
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
