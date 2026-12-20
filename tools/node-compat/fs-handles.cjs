// Node-shaped descriptor operations over opaque native generation-owned IDs.
// JS only manages argument normalization and stream backpressure.
const {Buffer}=require('buffer');
const {Readable,Writable}=require('stream');
const {taskSync,taskAsync}=require('./bridge.cjs');
const {ownership,permissions,descriptor,timestamp,creationMode}=require('./fs-metadata.ts');
const MAX=8*1024*1024;
const fail=(message,code='ERR_INVALID_ARG_TYPE')=>Object.assign(TypeError(message),{code});
const mode=(v,def=0o666)=>{if(v===undefined||v===null)return def;if(typeof v!=='number'&&typeof v!=='string')throw fail('invalid file mode');if(typeof v==='string'&&/^[0-7]+$/.test(v))v=parseInt(v,8);if(!Number.isInteger(v)||v<0||v>0o777)throw fail('invalid file mode','ERR_INVALID_ARG_VALUE');return v};
const {stringToFlags:checkFlags}=require('./fs-flags.ts');
const pos=v=>v===undefined||v===null||v===-1?null:(Number.isSafeInteger(v)&&v>=0?v:(()=>{throw fail('invalid file position','ERR_OUT_OF_RANGE')})());
const id=v=>{if(typeof v!=='number')throw fail('The "fd" argument must be of type number. Received '+require('./argument-errors.ts').received(v));if(!Number.isSafeInteger(v)||(v<3&&v!==1))throw fail('invalid file descriptor','EBADF');return v};
const view=v=>{if(!ArrayBuffer.isView(v))throw fail('The "buffer" argument must be a Buffer or ArrayBufferView');return Buffer.from(v.buffer,v.byteOffset,v.byteLength)};
const mustCallback=cb=>{if(typeof cb!=='function')throw fail('callback required');return cb};
const wrap=(start,cb,unpack)=>{mustCallback(cb);start().then(v=>unpack?cb(null,...unpack(v)):cb(null,v),e=>cb(e))};
const wrapVoid=(start,cb)=>{mustCallback(cb);start().then(()=>cb(null),e=>cb(e))};
function checkRange(b,offset,length){
 if(!Number.isSafeInteger(offset)||!Number.isSafeInteger(length)||offset<0||length<0||offset>b.length||length>b.length-offset||length>MAX)throw fail('invalid buffer range','ERR_OUT_OF_RANGE');
}
function readArgs(buffer,offset,length,position){
 if(buffer&&typeof buffer==='object'&&!ArrayBuffer.isView(buffer)){const o=buffer;buffer=o.buffer??Buffer.alloc(16384);offset=o.offset;length=o.length;position=o.position}
 else if(offset&&typeof offset==='object'){const o=offset;offset=o.offset;length=o.length;position=o.position}
 const bytes=view(buffer);offset=offset??0;length=Number(length??bytes.length-offset);checkRange(bytes,offset,length);return {buffer,bytes,offset,length,position:pos(position)};
}
function writeArgs(data,offset,length,position){
 if(typeof data==='string'){
  if(typeof offset==='string')offset=undefined;
  const bytes=Buffer.from(data,typeof length==='string'?length:'utf8');checkRange(bytes,0,bytes.length);return {buffer:data,bytes,position:pos(offset)}}
 if(offset&&typeof offset==='object'){const o=offset;offset=o.offset;length=o.length;position=o.position}
 const bytes=view(data);offset=offset??0;length=length??bytes.length-offset;checkRange(bytes,offset,length);return {buffer:data,bytes:bytes.subarray(offset,offset+length),position:pos(position)};
}
function sync(op,fd,args=[],bytes){return taskSync('fs.fd.'+op,[id(fd),...args],bytes)}
function call(op,fd,args=[],bytes){return taskAsync('fs.fd.'+op,[id(fd),...args],bytes)}
function install(fs,promises,Stats,name,decorate,output,gather,abort){
 function openS(p,flags='r',m){p=name(p);try{return taskSync('fs.fd.open',[p,checkFlags(flags),creationMode(mode(m),0o666)])}catch(e){throw decorate(e,'open',p)}}
 async function openA(p,flags='r',m){p=name(p);try{return await taskAsync('fs.fd.open',[p,checkFlags(flags),creationMode(mode(m),0o666)])}catch(e){throw decorate(e,'open',p)}}
 function readS(fd,r){const data=sync('read',fd,[r.length,r.position]);r.bytes.set(data,r.offset);return data.length}
 async function readA(fd,r){const data=await call('read',fd,[r.length,r.position]);r.bytes.set(data,r.offset);return {bytesRead:data.length,buffer:r.buffer}}
 function writeS(fd,r){return sync('write',fd,[r.position],r.bytes)}
 async function writeA(fd,r){return {bytesWritten:await call('write',fd,[r.position],r.bytes),buffer:r.buffer}}
 function readvBuf(buffers){if(!Array.isArray(buffers))throw fail('buffers must be an array');const views=buffers.map(view),length=views.reduce((n,b)=>n+b.length,0);if(length>MAX)throw fail('vector byte budget','ERR_OUT_OF_RANGE');return {views,length}}
 function scatter(data,views){let n=0;for(const b of views){const k=Math.min(b.length,data.length-n);if(k<=0)break;b.set(data.subarray(n,n+k));n+=k}return n}
 function readvS(fd,buffers,position){const {views,length}=readvBuf(buffers);return scatter(sync('read',fd,[length,pos(position)]),views)}
 async function readvA(fd,buffers,position){const {views,length}=readvBuf(buffers);return {bytesRead:scatter(await call('read',fd,[length,pos(position)]),views),buffers}}
 function writevBytes(buffers){const {views,length}=readvBuf(buffers);return Buffer.concat(views,length)}
 function writevS(fd,buffers,position){return sync('write',fd,[pos(position)],writevBytes(buffers))}
 async function writevA(fd,buffers,position){return {bytesWritten:await call('write',fd,[pos(position)],writevBytes(buffers)),buffers}}
 const RAW_READ=Symbol("Cavetto internal stream read");
 class FileHandle extends require('events').EventEmitter{
   #fd;#closePromise;#pending=new Set();
   constructor(fd){super();this.#fd=id(fd)}
   get fd(){return this.#fd}
   #run(f){if(this.#fd<0)return Promise.reject(fail('file handle closed','EBADF'));let p;try{p=Promise.resolve(f(this.#fd))}catch(e){return Promise.reject(e)}this.#pending.add(p);p.then(()=>this.#pending.delete(p),()=>this.#pending.delete(p));return p}
   [RAW_READ](length,position){return this.#run(async fd=>{const bytes=await call('read',fd,[length,pos(position)]);return Buffer.from(bytes.buffer,bytes.byteOffset,bytes.byteLength)})}
   read(buffer=Buffer.alloc(16384),offset,length,position){return this.#run(fd=>readA(fd,readArgs(buffer,offset,length,position)))}
   write(data,offset,length,position){return this.#run(fd=>writeA(fd,writeArgs(data,offset,length,position)))}
   readv(buffers,p){return this.#run(fd=>readvA(fd,buffers,p))}
   writev(buffers,p){return this.#run(fd=>writevA(fd,buffers,p))}
   chown(uid,gid){return this.#run(async fd=>{await call('chown',fd,ownership(uid,gid))})}
   chmod(mode){return this.#run(async fd=>{await call('chmod',fd,[permissions(mode)])})}
   utimes(at,mt){return this.#run(async fd=>{await call('utimes',fd,[timestamp(at),timestamp(mt)])})}
   stat(){return this.#run(async fd=>new Stats(await call('stat',fd)))}
   truncate(length=0){return this.#run(async fd=>{await call('truncate',fd,[length])})}
   sync(){return this.#run(async fd=>{await call('sync',fd)})}
   datasync(){return this.#run(async fd=>{await call('datasync',fd)})}
   readFile(o){return this.#run(async fd=>{abort(o?.signal);const b=await call('readFile',fd);abort(o?.signal);return output(b,o)})}
   writeFile(d,o){return this.#run(async fd=>{const b=await gather(d,o);abort(o?.signal);await call('writeFile',fd,[],b);abort(o?.signal)})}
   appendFile(d,o){return this.writeFile(d,o)} // Same descriptor flags/cursor as Node.
   close(){
     if(this.#closePromise)return this.#closePromise;
     const fd=this.#fd;this.#fd=-1;
     this.#closePromise=(async()=>{await Promise.allSettled([...this.#pending]);await call('close',fd);this.emit('close')})();
     return this.#closePromise;
   }
   createReadStream(o){return new ReadStream(null,{...o,fd:this})}
   createWriteStream(o){return new WriteStream(null,{...o,fd:this})}
 }
 Object.assign(fs,{
   openSync:openS,open(p,flags,m,cb){if(typeof flags==='function'){cb=flags;flags='r';m=undefined}else if(typeof m==='function'){cb=m;m=undefined}mustCallback(cb);p=name(p);flags=checkFlags(flags??'r');m=mode(m);wrap(()=>openA(p,flags,m),cb)},
   closeSync(fd){sync('close',fd)},close(fd,cb){id(fd);wrapVoid(()=>call('close',fd),cb)},
   readSync(fd,buffer,offset,length,position){return readS(fd,readArgs(buffer,offset,length,position))},
   read(fd,buffer,offset,length,position,cb){
     // Node supports positional form, (fd, buffer, options, cb),
     // (fd, options, cb) and (fd, cb).
     if(typeof buffer==='function'){cb=buffer;buffer=Buffer.alloc(16384)}
     else if(typeof offset==='function'){cb=offset;offset=undefined}
     else if(typeof length==='function'){cb=length;length=undefined}
     else if(typeof position==='function'){cb=position;position=undefined}
     wrap(()=>readA(fd,readArgs(buffer,offset,length,position)),cb,r=>[r.bytesRead,r.buffer]);
   },
   writeSync(fd,data,offset,length,position){return writeS(fd,writeArgs(data,offset,length,position))},
   write(fd,data,offset,length,position,cb){
     if(typeof offset==='function'){cb=offset;offset=undefined}
     else if(typeof length==='function'){cb=length;length=undefined}
     else if(typeof position==='function'){cb=position;position=undefined}
     wrap(()=>writeA(fd,writeArgs(data,offset,length,position)),cb,r=>[r.bytesWritten,r.buffer]);
   },
   readvSync:readvS,writevSync:writevS,
   readv(fd,buffers,p,cb){if(typeof p==='function'){cb=p;p=null}wrap(()=>readvA(fd,buffers,p),cb,r=>[r.bytesRead,r.buffers])},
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
   fstatSync(fd){return new Stats(sync('stat',fd))},fstat(fd,o,cb){if(typeof o==='function')cb=o;wrap(()=>call('stat',fd).then(m=>new Stats(m)),cb)},
   ftruncateSync(fd,n=0){sync('truncate',fd,[n])},ftruncate(fd,n,cb){if(typeof n==='function'){cb=n;n=0}wrapVoid(()=>call('truncate',fd,[n]),cb)},
   fsyncSync(fd){sync('sync',fd)},fsync(fd,cb){wrapVoid(()=>call('sync',fd),cb)},
   fdatasyncSync(fd){sync('datasync',fd)},fdatasync(fd,cb){wrapVoid(()=>call('datasync',fd),cb)},
 });
 promises.open=async(p,flags='r',m)=>new FileHandle(await openA(p,flags,m));
 const readFileSync=fs.readFileSync,writeFileSync=fs.writeFileSync,appendFileSync=fs.appendFileSync;
 const readFile=promises.readFile,writeFile=promises.writeFile,appendFile=promises.appendFile;
 const dataBytes=(d,o)=>typeof d==='string'?Buffer.from(d,typeof o==='string'?o:o?.encoding||'utf8'):view(d);
 fs.readFileSync=(p,o)=>typeof p==='number'?output(sync('readFile',p),o):readFileSync(p,o);
 fs.writeFileSync=(p,d,o)=>typeof p==='number'?(sync('writeFile',p,[],dataBytes(d,o)),undefined):writeFileSync(p,d,o);
 fs.appendFileSync=(p,d,o)=>typeof p==='number'?fs.writeFileSync(p,d,o):appendFileSync(p,d,o);
 promises.readFile=(p,o)=>p instanceof FileHandle?p.readFile(o):readFile(p,o);
 promises.writeFile=(p,d,o)=>p instanceof FileHandle?p.writeFile(d,o):writeFile(p,d,o);
 promises.appendFile=(p,d,o)=>p instanceof FileHandle?p.appendFile(d,o):appendFile(p,d,o);
 fs.readFile=(p,o,cb)=>{if(typeof o==='function'){cb=o;o=undefined}wrap(()=>typeof p==='number'?call('readFile',p).then(v=>output(v,o)):promises.readFile(p,o),cb)};
 fs.writeFile=(p,d,o,cb)=>{if(typeof o==='function'){cb=o;o=undefined}wrapVoid(()=>typeof p==='number'?gather(d,o).then(b=>call('writeFile',p,[],b)):promises.writeFile(p,d,o),cb)};
 fs.appendFile=(p,d,o,cb)=>{if(typeof o==='function'){cb=o;o=undefined}wrapVoid(()=>typeof p==='number'?gather(d,o).then(b=>call('writeFile',p,[],b)):promises.appendFile(p,d,o),cb)};
 function streamHandle(owner,p,o,flags){
   const existing=o.fd;if(existing!==undefined&&existing!==null){
     owner.handle=existing instanceof FileHandle?existing:new FileHandle(existing);owner.fd=owner.handle.fd;
     return Promise.resolve(owner.handle)
   }
   owner.pending=true;return promises.open(p,o.flags||flags,o.mode).then(h=>{owner.pending=false;owner.handle=h;owner.fd=h.fd;owner.emit('open',h.fd);owner.emit('ready');return h},e=>{owner.pending=false;throw e});
 }
 async function closeStream(owner,o){
   try{await owner.opening}catch{return}
   if(owner.handle&&o.autoClose!==false){await owner.handle.close();owner.fd=null}
 }
 function ReadStream(p,o={}){
     if(!(this instanceof ReadStream))return new ReadStream(p,o);
     if(typeof o==='string')o={encoding:o};
     if(o.fs)throw fail('custom stream filesystem unsupported','ENOTSUP');
     Readable.call(this,{highWaterMark:o.highWaterMark??65536,autoDestroy:o.autoClose!==false,emitClose:o.emitClose!==false,encoding:o.encoding,signal:o.signal});
     this.options={...o};this.path=p;this.fd=null;this.pending=false;this.bytesRead=0;this.position=o.start===undefined?null:pos(o.start);
     this.end=o.end===undefined?Infinity:pos(o.end);if(this.end===null||this.end<this.position)throw fail('invalid stream range','ERR_OUT_OF_RANGE');
     if(this.position===null&&this.end!==Infinity)this.position=0;
     this.opening=streamHandle(this,p,this.options,'r');this.opening.catch(e=>this.destroy(e));
 }
 Object.setPrototypeOf(ReadStream.prototype,Readable.prototype);
 ReadStream.prototype._read=function(size){
     if(this.reading)return;this.reading=true;
     (async()=>{const h=await this.opening;if(this.destroyed)return;
       let count=Math.min(Math.max(size,1),65536);
       if(this.position!==null)count=Math.min(count,this.end-this.position+1);
       if(count<=0){this.reading=false;this.push(null);return}
       // The stream owns its output; unlike fs.read(callerBuffer), it can
       // consume the Rust-owned external ArrayBuffer without a second copy.
       const data=await h[RAW_READ](count,this.position);const bytesRead=data.length;
       this.reading=false;if(this.destroyed)return;
       if(!bytesRead){this.push(null);return}
       this.bytesRead+=bytesRead;if(this.position!==null)this.position+=bytesRead;
       this.push(data);
     })().catch(e=>{this.reading=false;this.destroy(e)});
 };
 ReadStream.prototype._destroy=function(e,cb){closeStream(this,this.options).then(()=>cb(e),err=>cb(e||err))};
 ReadStream.prototype.close=function(cb){if(cb)this.once('close',cb);this.options.autoClose=true;this.destroy()};
 function WriteStream(p,o={}){
     if(!(this instanceof WriteStream))return new WriteStream(p,o);
     if(typeof o==='string')o={encoding:o};
     if(o.fs)throw fail('custom stream filesystem unsupported','ENOTSUP');
     Writable.call(this,{highWaterMark:o.highWaterMark??65536,autoDestroy:o.autoClose!==false,emitClose:o.emitClose!==false,defaultEncoding:o.encoding,signal:o.signal});
     this.options={...o};this.path=p;this.fd=null;this.pending=false;this.bytesWritten=0;this.position=o.start===undefined?null:pos(o.start);
     this.opening=streamHandle(this,p,this.options,'w');this.opening.catch(e=>this.destroy(e));
 }
 Object.setPrototypeOf(WriteStream.prototype,Writable.prototype);
 WriteStream.prototype._write=function(chunk,encoding,cb){
     (async()=>{const h=await this.opening;let at=0;while(at<chunk.length){if(this.destroyed)throw fail('stream destroyed','ABORT_ERR');const n=Math.min(chunk.length-at,MAX);const {bytesWritten}=await h.write(chunk,at,n,this.position);if(!bytesWritten)throw fail('zero progress writing file','EIO');at+=bytesWritten;this.bytesWritten+=bytesWritten;if(this.position!==null)this.position+=bytesWritten;}})().then(()=>cb(),cb);
 };
 WriteStream.prototype._final=function(cb){this.opening.then(()=>cb(),cb)};
 WriteStream.prototype._destroy=function(e,cb){closeStream(this,this.options).then(()=>cb(e),err=>cb(e||err))};
 WriteStream.prototype.close=function(cb){if(cb)this.once('close',cb);this.options.autoClose=true;if(this.writableFinished)this.destroy();else{this.once('finish',()=>this.destroy());this.end()}};
 Object.assign(fs,{ReadStream,WriteStream,createReadStream:(p,o)=>new ReadStream(p,o),createWriteStream:(p,o)=>new WriteStream(p,o)});
}
module.exports=install;
