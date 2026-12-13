// All file paths are virtual paths under the operator-granted app directory.
const {Buffer}=require('buffer'),{Readable,Writable}=require('stream');
const {taskSync,taskAsync}=require('./bridge.cjs');
const encoding=o=>typeof o==='string'?o:o?.encoding;
function name(p){
  if(p&&typeof p==='object'&&p.protocol==='file:'){if(p.host)throw Error('EACCES: file URL host');return decodeURIComponent(p.pathname)}
  if(Buffer.isBuffer(p))p=p.toString();
  if(typeof p!=='string')throw Object.assign(TypeError('path must be a string, Buffer, or file URL'),{code:'ERR_INVALID_ARG_TYPE'});
  return p;
}
function toBytes(d,o){return typeof d==='string'?Buffer.from(d,encoding(o)||'utf8'):Buffer.from(d.buffer||d,d.byteOffset||0,d.byteLength);}
function output(d,o){const b=Buffer.from(d.buffer,d.byteOffset,d.byteLength),enc=encoding(o);return enc&&enc!=='buffer'?b.toString(enc):b;}
function wrap(p,cb){if(typeof cb!=='function')throw TypeError('callback required');p.then(v=>cb(null,v),e=>cb(e));}
class Stats {
 constructor(m){Object.assign(this,m);this.mtime=new Date(m.mtimeMs||0);this.atime=new Date(m.atimeMs||0);this.birthtime=new Date(m.birthtimeMs||0);this.mode=m.directory?0o40700:m.file?0o100600:0;}
 isFile(){return this.file}isDirectory(){return this.directory}isSymbolicLink(){return this.symlink}
 isBlockDevice(){return false}isCharacterDevice(){return false}isFIFO(){return false}isSocket(){return false}
}
class Dirent extends Stats{constructor(m){super(m);this.name=m.name}}
function decorate(e,op,p){
 const sys=({read:'open',write:'open',access:'access'})[op]||op;
 const text=({EEXIST:'file already exists',ENOENT:'no such file or directory',EISDIR:'illegal operation on a directory',ENOTDIR:'not a directory',EACCES:'permission denied'})[e.code];
 if(text){e.path=p;e.syscall=sys;e.message=e.code+': '+text+', '+sys+" '"+p+"'";}
 return e;
}
const s=(op,p,...a)=>{p=name(p);try{return taskSync('fs.'+op,[p,...a])}catch(e){throw decorate(e,op,p)}};
const a=async(op,p,...args)=>{p=name(p);try{return await taskAsync('fs.'+op,[p,...args])}catch(e){throw decorate(e,op,p)}};
const abort=signal=>{if(signal?.aborted)throw Object.assign(Error('The operation was aborted'),{name:'AbortError',code:'ABORT_ERR'})};
async function gather(data,o){
 const signal=o?.signal;abort(signal);
 if(typeof data==='string'||ArrayBuffer.isView(data))return toBytes(data,o);
 if(!data||!(data[Symbol.asyncIterator]||data[Symbol.iterator]))throw Object.assign(TypeError('invalid file data'),{code:'ERR_INVALID_ARG_TYPE'});
 const chunks=[];let length=0;
 for await(const chunk of data){abort(signal);if(typeof chunk!=='string'&&!ArrayBuffer.isView(chunk))throw Object.assign(TypeError('invalid file chunk'),{code:'ERR_INVALID_ARG_TYPE'});const b=toBytes(chunk,o);length+=b.length;if(length>8*1024*1024)throw Object.assign(Error('file budget'),{code:'EFBIG'});chunks.push(b)}
 abort(signal);return Buffer.concat(chunks,length);
}

const fs={
 constants:{F_OK:0,R_OK:4,W_OK:2,X_OK:1},
 Stats,Dirent,
 readFileSync(p,o){return output(s('read',p),o)},
 writeFileSync(p,d,o){taskSync('fs.write',[name(p),o?.flag||'w'],toBytes(d,o))},
 appendFileSync(p,d,o){taskSync('fs.write',[name(p),o?.flag||'a'],toBytes(d,o))},
 statSync(p){return new Stats(s('stat',p))},lstatSync(p){return new Stats(s('lstat',p))},
 mkdirSync(p,o){s('mkdir',p,o?.recursive===true)},
 readdirSync(p,o){return s('readdir',p).map(v=>o?.withFileTypes?new Dirent(v):v.name).sort((x,y)=>String(x.name||x).localeCompare(String(y.name||y)))},
 unlinkSync(p){s('unlink',p)},rmdirSync(p){s('rmdir',p)},renameSync(p,q){s('rename',p,name(q))},
 accessSync(p,mode=0){if(mode!==0)throw Object.assign(Error('ENOTSUP: access mode'),{code:'ENOTSUP'});s('access',p)},
 existsSync(p){try{s('access',p);return true}catch{return false}},
};
const promises={
 async readFile(p,o){abort(o?.signal);const v=await a('read',p);abort(o?.signal);return output(v,o)},
 async writeFile(p,d,o){p=name(p);const data=await gather(d,o);abort(o?.signal);try{await taskAsync('fs.write',[p,o?.flag||'w'],data)}catch(e){throw decorate(e,'write',p)}abort(o?.signal)},
 async appendFile(p,d,o){return promises.writeFile(p,d,{...(typeof o==='string'?{encoding:o}:o),flag:o?.flag||'a'})},
 async stat(p){return new Stats(await a('stat',p))},async lstat(p){return new Stats(await a('lstat',p))},
 async mkdir(p,o){await a('mkdir',p,o?.recursive===true)},
 async readdir(p,o){return (await a('readdir',p)).map(v=>o?.withFileTypes?new Dirent(v):v.name).sort((x,y)=>String(x.name||x).localeCompare(String(y.name||y)))},
 async unlink(p){await a('unlink',p)},async rmdir(p){await a('rmdir',p)},async rename(p,q){await a('rename',p,name(q))},
 async access(p,mode=0){if(mode!==0)throw Object.assign(Error('ENOTSUP: access mode'),{code:'ENOTSUP'});await a('access',p)}
};
for(const k of Object.keys(promises))fs[k]=(...args)=>{const cb=args.pop();wrap(promises[k](...args),cb)};
fs.exists=(p,cb)=>promises.access(p).then(()=>cb(true),()=>cb(false));
fs.promises=promises;
// Whole-file bounded stream adapter; general descriptor/open and range/seek
// semantics remain unsupported, so do not advertise arbitrary file handles.
fs.createReadStream=(p,o={})=>{
 if(o.start!==undefined||o.end!==undefined)throw Error('ENOTSUP: range stream');
 const r=new Readable({read(){if(this.started)return;this.started=true;promises.readFile(p).then(b=>{this.push(b);this.push(null)},e=>this.destroy(e))}});
 if(o.encoding)r.setEncoding(o.encoding);return r;
};
module.exports=fs;
