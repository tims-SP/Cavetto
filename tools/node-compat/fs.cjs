// All file paths are virtual paths under the operator-granted app directory.
const {Buffer}=require('buffer');
const {finishRequest}=require('./request-completion.ts');
const {Dir,directoryOptions,readdirOptions,dirOptions,orderedEntries}=require('./fs-directory.ts');
const {taskSync,taskAsync}=require('./bridge.cjs');
const {encoding,toBytes,gatherBytes}=require('./fs-write-args.cjs');
const {received}=require('./argument-errors.ts');
const {isByteArray,rawBytes}=require('./buffer-read.ts');
// Bind the actual Uint8Array range before inspecting its contents. A path
// may be a subview, alias reusable memory, or shadow toString and length.
function pathInput(value,label){
  let path=value;
  if(isByteArray(path))path=Buffer.from(rawBytes(path));
  else if(path instanceof URL)path=require('./url-helpers.ts').fileURLToPath(path);
  else if(typeof path!=='string')throw Object.assign(TypeError('The "' + label + '" argument must be of type string or an instance of Buffer or URL. Received ' + received(value)),{code:'ERR_INVALID_ARG_TYPE'});
  if(typeof path==='string'?path.includes('\0'):path.includes(0)){
    const display=require('./util-format.ts').inspectValue(value).replace(/\\\\|\\u0000/g,part=>part==='\\u0000'?'\\x00':part);
    throw Object.assign(TypeError("The argument '"+label+"' must be a string, Uint8Array, or URL without null bytes. Received "+display),{code:'ERR_INVALID_ARG_VALUE'});
  }
  return path;
}
function rawPath(p,label='path'){return pathInput(p,label).toString()}
// Retain original Unix bytes when UTF-8 cannot round-trip the name. The
// marker stays private so ordinary path arguments still get type checked.
const binaryPaths=new WeakSet();
function name(p,label='path',directory){
  if(binaryPaths.has(p))return p;
  return providerName(pathInput(p,label),directory);
}
function providerName(p,directory){
  const text=typeof p==='string'?p:p.toString();
  if(typeof p!=='string'&&process.platform!=='win32'&&!Buffer.from(text).equals(p)){
    const base=directory??process.cwd();
    const path=base==='/'||p[0]===47?p:Buffer.concat([Buffer.from(base+'/'),p]);
    const record=Object.freeze({unixBytes:path.toString('base64')});
    binaryPaths.add(record);
    return record;
  }
  p=text;
  // Empty Linux names must reach the provider unchanged. Prefixing cwd
  // would turn rm('') or rename('') into a request for the directory.
  if(p===''&&process.platform==='linux')return p;
  const cwd=directory??process.cwd();
  return cwd==='/'||p.startsWith('/')?p:cwd+'/'+p;
}
function output(d,o){const b=Buffer.from(d.buffer,d.byteOffset,d.byteLength),enc=encoding(o);return enc&&enc!=='buffer'?b.toString(enc):b;}
function wrap(start,cb,voidResult){
 if(typeof cb!=='function')throw Object.assign(TypeError('callback required'),{code:'ERR_INVALID_ARG_TYPE'});
 const {AsyncResource}=require('./async-context.cjs');
 const pending=start();
 let resource;
 function finish(...args){
  if(!resource)return cb(...args);
  try{return resource.runInAsyncScope(cb,undefined,...args)}finally{resource.emitDestroy()}
 }
 finishRequest(pending,v=>voidResult?finish(null):finish(null,v),e=>finish(e));
 resource=new AsyncResource('FSREQCALLBACK');
}
const {Stats,BigIntStats,LegacyStats}=require('./fs-stats.cjs');
class Dirent extends Stats {
 constructor(m, parentPath, filename) {
  if(typeof parentPath==='number'){
   const type=parentPath;
   super({file:type===1,directory:type===2,symlink:type===3,socket:type===5,
     mode:({4:0o010000,5:0o140000,6:0o020000,7:0o060000})[type]});
   this.name=m;
   this.parentPath=filename;
   return;
  }
  super(m);
  this.name=filename;
  this.parentPath=parentPath;
 }
}
function encoded(path, options) {
 const enc=encoding(options);
 return enc==='buffer'?Buffer.from(path):enc||Buffer.isBuffer(path)?Buffer.from(path).toString(enc||'utf8'):path;
}
function pathResult(value,options){
 // Decode a provider-owned byte path only at this boundary. In particular,
 // encoding:'buffer' must round-trip an opaque path into the next operation.
 return encoded(typeof value==='string'?value:Buffer.from(value.unixBytes,'base64'),options);
}
// Capture encoding before submitting a native pathname request. In particular,
// a caller changing options later must not turn an opaque result into text.
function syncPathResult(op,path,options){
 const enc=directoryOptions(options).encoding;
 return pathResult(namedSync(op,name(path)),enc);
}
function asyncPathResult(op,path,options,label){
 const enc=directoryOptions(options).encoding;
 return namedAsync(op,name(path,label)).then(value=>pathResult(value,enc));
}
function openDirectory(root,entries,options){
 for(const entry of entries){
  if(entry.nameBytes)entry.name=Buffer.from(entry.nameBytes,'base64');
  if(entry.prefixBytes)entry.prefix=Buffer.from(entry.prefixBytes,'base64');
 }
 return new Dir(root.parent,entries,options,(parent,filename,type,prefix)=>{
  let lookup=parent;
  if(type===0&&prefix!==undefined){
   lookup=prefix?joinPath(root.lookup,Buffer.from(prefix,'latin1')):root.lookup;
  }
  return getDirent(parent,filename,type,null,leaf=>encoded(leaf,options),lookup);
 });
}
async function openDirectoryAsync(root,options){
 const opts=dirOptions(options);
 return openDirectory(root,await namedAsync('readdir',root.base,opts.recursive),opts);
}
// Deferred reads need an absolute virtual name without normalizing away
// empty names, trailing slashes or bytes that cannot round-trip through UTF-8.
function absoluteName(base){
 const raw=binaryPaths.has(base)?Buffer.from(base.unixBytes,'base64'):base;
 return Buffer.isBuffer(raw)?(raw[0]===47?raw:joinPath('/',raw)):
   !raw||raw.startsWith('/')?raw:'/'+raw;
}
// Keep the caller's spelling separate from the absolute virtual path
// used by delayed lookups, even when the original cwd was '/'.
function boundPath(path,label='path',directory){
 const parent=binaryPaths.has(path)?Buffer.from(path.unixBytes,'base64'):
   pathInput(path,label);
 const base=providerName(parent,directory);
 return {parent,base,lookup:absoluteName(base)};
}
function listing(root, entries, options, stack=false) {
 return orderedEntries(entries,stack).map(entry=>{
  const leaf=entry.nameBytes?Buffer.from(entry.nameBytes,'base64'):entry.name;
  const prefix=entry.prefixBytes?Buffer.from(entry.prefixBytes,'base64'):entry.prefix;
  if(!options?.withFileTypes){
   if(!prefix)return encoded(leaf,options);
   return encoded(Buffer.concat([Buffer.from(prefix),Buffer.from('/'),Buffer.from(leaf)]),options);
  }
  const parent=!prefix?root:Buffer.isBuffer(root)||Buffer.isBuffer(prefix)?
    joinPath(root,prefix):require('node:path').posix.join(root,prefix);
  const {nameBytes,prefixBytes,...metadata}=entry;
  return new Dirent(metadata,parent,encoded(leaf,options));
 });
}
function missingEntry(error){
 return error.code==='ENOENT'||error.code==='ENOTDIR';
}
async function statAsync(op,p,options){
 const path=name(p),signal=options?.signal;
 abort(signal);
 const bigint=options?.bigint===true;
 // Only stat offers throwIfNoEntry for the callback and promise forms.
 const optional=op==='stat'&&options?.throwIfNoEntry===false;
 let metadata;
 try{metadata=await namedAsync(op,path,bigint)}
 catch(error){
   if(optional&&missingEntry(error))return undefined;
   throw error;
 }
 abort(signal);
 return Stats.fromMetadata(metadata,{bigint});
}
function statPathSync(op,p,options){
 const path=name(p),bigint=options?.bigint===true,optional=options?.throwIfNoEntry===false;
 let metadata;
 try{metadata=namedSync(op,path,bigint)}
 catch(error){
   if(optional&&missingEntry(error))return undefined;
   throw error;
 }
 return Stats.fromMetadata(metadata,{bigint});
}
const COPYFILE_EXCL=1;
const COPYFILE_FICLONE_FORCE=4;
function copyOptions(mode) {
 if(mode==null)mode=0;
 if(typeof mode!=='number')throw Object.assign(TypeError('mode must be int32 or null/undefined'),{code:'ERR_INVALID_ARG_TYPE'});
 if(!Number.isFinite(mode))throw Object.assign(RangeError('mode is out of range'),{code:'ERR_OUT_OF_RANGE'});
 mode=Math.trunc(mode);
 if(mode<0||mode>7)throw Object.assign(RangeError('mode is out of range: >= 0 && <= 7'),{code:'ERR_OUT_OF_RANGE'});
 const flag=(mode&COPYFILE_EXCL)?'wx':'w';
 // An optional reflink may fall back to a regular copy.
 return {__proto__:null,flag,forced:(mode&COPYFILE_FICLONE_FORCE)!==0};
}
// Bind both sides before reading any data. A later chdir or a caller
// reusing either Buffer/URL must not redirect the destination open.
function copyPaths(src,dest){
 const cwd=process.cwd();
 const input=boundPath(src,'src',cwd);
 const output=boundPath(dest,'dest',cwd);
 return {inputPath:input.lookup,outputPath:output.lookup,
   file:input.parent.toString(),target:output.parent.toString()};
}
function copyArgs(src,dest,mode){
 const {inputPath,outputPath,file,target}=copyPaths(src,dest);
 const options=copyOptions(mode);
 options.file=file;
 options.target=target;
 return [inputPath,outputPath,options];
}
function copyError(error,src,dest,options){
 return decorate(error,'copyfile',options.file??rawPath(src,'src'),options.target??rawPath(dest,'dest'));
}
function requireCopySupport(options){
 if(options.forced)throw Object.assign(Error('unsupported copy mode'),{code:'ENOTSUP'});
}
// Only cp supplies a replacement identity. Linux stages and publishes it
// within one scoped job. The task chooses its own private staging name.
function replacementArgs(src,dest,source,replace,preserve){
 return [name(src),name(dest),String(source.dev),String(source.ino),String(replace.dev),
  String(replace.ino),creationMode(Number(source.mode&0o777n),0o666),preserve];
}
function verifyReplacement(expected,current){
 if(current.dev!==expected.dev||current.ino!==expected.ino||
    !(current.isFile()||current.isSymbolicLink())){
  throw Object.assign(Error('copy destination changed'),{code:'EACCES'});
 }
}
// Creation honors the application and host masks. A subsequent chmod
// is owner-only, so avoid it when the destination mode already matches.
function copySync(src,dest,options,source,preserve,replace){
 try{
  requireCopySupport(options);
  if(replace&&process.platform==='linux'){
   taskSync('fs.copyReplace',replacementArgs(src,dest,source,replace,preserve));
   return;
  }
  const data=fs.readFileSync(src);
  const bits=fs.statSync(src).mode&0o777;
  if(replace){
   verifyReplacement(replace,fs.lstatSync(dest,{bigint:true}));
   fs.unlinkSync(dest);
  }
  const fd=fs.openSync(dest,replace?'wx':options.flag,bits);
  try{
   fs.writeFileSync(fd,data);
   if((fs.fstatSync(fd).mode&0o777)!==bits)fs.fchmodSync(fd,bits&0o700);
  }finally{fs.closeSync(fd)}
 }catch(error){throw copyError(error,src,dest,options)}
}
async function copyAsync(src,dest,options,source,preserve,replace){
 try{
  requireCopySupport(options);
  if(replace&&process.platform==='linux'){
   await taskAsync('fs.copyReplace',replacementArgs(src,dest,source,replace,preserve));
   return;
  }
  const data=await promises.readFile(src);
  const mode=(await promises.stat(src)).mode&0o777;
  if(replace){
   verifyReplacement(replace,await promises.lstat(dest,{bigint:true}));
   await promises.unlink(dest);
  }
  const handle=await promises.open(dest,replace?'wx':options.flag,mode);
  try{
   await handle.writeFile(data);
   if(((await handle.stat()).mode&0o777)!==mode)await handle.chmod(mode&0o700);
  }finally{await handle.close()}
 }catch(error){throw copyError(error,src,dest,options)}
}
let warnedTemplate=false;
function tempRequest(prefix,options){
 const enc=directoryOptions(options).encoding;
 prefix=pathInput(prefix,'prefix');
 if(!warnedTemplate&&(typeof prefix==='string'?prefix.endsWith('X'):prefix[prefix.length-1]===0x58)){
  warnedTemplate=true;
  process.emitWarning('mkdtemp() templates ending with X are not portable. For details see: https://nodejs.org/api/fs.html');
 }
 return {prefix,enc,directory:process.cwd(),mode:creationMode(0o700,0o777)};
}
function temporary(prefix) {
 const chars='abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789';
 const bytes=globalThis.crypto.getRandomValues(new Uint8Array(6));
 const suffix=Array.from(bytes,v=>chars[v%chars.length]).join('');
 return Buffer.isBuffer(prefix)?Buffer.concat([prefix,Buffer.from(suffix)]):prefix+suffix;
}
// Separate the user-facing encoding from the provider path. A relative
// prefix and its byte representation stay fixed across asynchronous retries.
function* temporaryCandidates({prefix,enc,directory,mode}){
 for(let i=0;i<16;i++){
  const raw=temporary(prefix);
  yield {raw,target:providerName(raw,directory),path:encoded(raw,enc),mode};
 }
 throw Object.assign(Error('temporary directory collision'),{code:'EEXIST'});
}
function createTempSync(request,disposable=false){
 for(const {raw,target,path,mode} of temporaryCandidates(request)){
  try{
   const identity=namedSync('mkdir',target,false,mode,disposable);
   return {path,target,identity};
  }catch(e){if(e.code!=='EEXIST')throw decorate(e,'mkdtemp',raw)}
 }
}
async function createTemp(request,disposable=false){
 for(const {raw,target,path,mode} of temporaryCandidates(request)){
  try{
   const identity=await namedAsync('mkdir',target,false,mode,disposable);
   return {path,target,identity};
  }catch(e){if(e.code!=='EEXIST')throw decorate(e,'mkdtemp',raw)}
 }
}
const {lengthOption}=require('./fs-metadata.ts');
function accessMode(mode=0){
 if(typeof mode!=='number')throw Object.assign(TypeError('Access mode must be a number'),{code:'ERR_INVALID_ARG_TYPE'});
 if(!Number.isInteger(mode)||mode<0||mode>7)throw Object.assign(RangeError('Access mode must be between 0 and 7'),{code:'ERR_OUT_OF_RANGE'});
 return mode;
}
function decorate(e,op,p,dest){
 if(binaryPaths.has(p))p=Buffer.from(p.unixBytes,'base64').toString();
 if(dest!==undefined&&binaryPaths.has(dest))dest=Buffer.from(dest.unixBytes,'base64').toString();
 const entry=require('./linux-constants.json').systemErrors.find(([,s])=>s[0]===e.code);
 if(!entry)return e;
 e.errno=entry[0];
 if(e.code==='EISDIR'&&op==='read'){
  e.syscall='read';
  e.message='EISDIR: illegal operation on a directory, read';
  delete e.path;
  delete e.dest;
  return e;
 }
 const sys=({truncate:'open',readdir:'scandir',read:'open',write:'open',access:'access',utimes:'utime',lutimes:'utime'})[op]||op;
 e.syscall=sys;
 const text=entry[1][1];
 if(dest!==undefined){
  e.path=p;
  e.dest=dest;
  e.message=e.code+': '+text+', '+sys+" '"+p+"' -> '"+dest+"'";
 }else{
  e.path=p;
  delete e.dest;
  e.message=e.code+': '+text+', '+sys+" '"+p+"'";
 }
 return e;
}
function operationError(error,op,path,other){
 if(op==='copyLink')return decorate(error,'cp',path,other);
 if(op==='symlink')return decorate(error,op,other,path);
 return decorate(error,op,path,op==='link'||op==='rename'?other:undefined);
}
// A name resolved while cwd is '/' can still be a relative string. Removal
// keeps that provider spelling across awaits, even if process.cwd() changes.
function namedSync(op,p,...args){
 try{return taskSync('fs.'+op,[p,...args])}catch(e){throw operationError(e,op,p,args[0])}
}
async function namedAsync(op,p,...args){
 try{return await taskAsync('fs.'+op,[p,...args])}catch(e){throw operationError(e,op,p,args[0])}
}
const s=(op,p,...args)=>namedSync(op,name(p),...args);
function a(op,p,...args){
 try{return namedAsync(op,name(p),...args)}catch(error){return Promise.reject(error)}
}
const abort=signal=>{if(signal?.aborted)throw Object.assign(Error('The operation was aborted',{cause:signal.reason}),{name:'AbortError',code:'ABORT_ERR'})};
const gather=(data,o)=>gatherBytes(data,o,abort);

const {statfsCounters,ownership,permissions,timestamp,creationMode}=require('./fs-metadata.ts');
function invalidMkdirType(value, expected, label) {
  return Object.assign(
    TypeError(`The "${label}" argument must be of type ${expected}. Received ${received(value)}`),
    {code:'ERR_INVALID_ARG_TYPE'});
}
function mkdirOptions(options,promise=false) {
  const simple=typeof options==='number'||typeof options==='string';
  const {recursive=false}=simple?{}:options??{};
  if(typeof recursive!=='boolean')throw invalidMkdirType(recursive,'boolean','options.recursive');
  const mode=simple?options:options?.mode;
  return [recursive,creationMode(promise&&mode===null?undefined:mode,0o777)];
}
function symlinkArgs(target,path,type) {
 if(type!=null&&!['file','dir','junction'].includes(type))
  throw Object.assign(TypeError('Invalid symlink type'),{code:'ERR_INVALID_ARG_VALUE'});
 // A relative link target is based at the link, never at process.cwd().
 const dest=process.platform==='linux'?name(target,'target','/'):rawPath(target,'target');
 return [name(path),dest,type];
}
function linkArgs(existing,path){return [name(existing,'existingPath'),name(path,'newPath')]}
const {validateRmOptions,validateRmdirOptions,removeSync,removeAsync}=require('./fs-rmdir.cjs');
let warnedRmdirRecursive = false;
function warnRmdirRecursive() {
  if (warnedRmdirRecursive) return;
  warnedRmdirRecursive = true;
  process.emitWarning(
    'In future versions of Node.js, fs.rmdir(path, { recursive: true }) ' +
    'will be removed. Use fs.rm(path, { recursive: true }) instead',
    'DeprecationWarning',
    'DEP0147'
  );
}

function rmSync(path, options) {
  const checked = validateRmOptions(options);
  removeSync(namedSync, 'rm', name(path), checked);
}

function remove(path, options) {
  return removeAsync(namedAsync, 'rm', path, options);
}

function rmdirSync(path, options) {
  const checked = validateRmdirOptions(options);
  const p = name(path);
  if (checked.recursive) warnRmdirRecursive();
  removeSync(namedSync, 'rmdir', p, checked);
}

async function rmdir(path, options) {
  const checked = validateRmdirOptions(options);
  const p = name(path);
  if (checked.recursive) warnRmdirRecursive();
  return removeAsync(namedAsync, 'rmdir', p, checked);
}

const fsConstants=Object.assign(Object.create(null),require('./linux-constants.json').fs,require('./fs-flags.ts').flags);
let warnedConstant=false, warnedExists=false;
function legacyConstant(key){
 if(!warnedConstant){
  warnedConstant=true;
  process.emitWarning('fs.'+key+' is deprecated, use fs.constants.'+key+' instead','DeprecationWarning','DEP0176');
 }
 return fsConstants[key];
}
const fs={
 lchmod:undefined,lchmodSync:undefined,
 linkSync(existing,path){s('link',...linkArgs(existing,path))},
 symlinkSync(target,path,type){s('symlink',...symlinkArgs(target,path,type))},
 readlinkSync(path,options){return syncPathResult('readlink',path,options)},
 chownSync(path,uid,gid){s('chown',name(path),...ownership(uid,gid))},
 lchownSync(path,uid,gid){s('lchown',name(path),...ownership(uid,gid))},
 statfsSync(p,o){
  const path=name(p),bigint=o?.bigint===true;
  return statfsCounters(namedSync('statfs',path),bigint);
 },
 utimesSync(p,at,mt){s('utimes',p,timestamp(at),timestamp(mt))},
 lutimesSync(p,at,mt){s('lutimes',p,timestamp(at),timestamp(mt))},
 chmodSync(p,mode){s('chmod',p,permissions(mode))},
 constants:Object.freeze(fsConstants),
 Stats:LegacyStats,Dirent,Dir,_toUnixTimestamp:timestamp,
 readFileSync(p,o){return output(s('read',p),o)},
 writeFileSync(p,d,o){taskSync('fs.write',[name(p),o?.flag??'w',creationMode(o?.mode,0o666)],toBytes(d,o))},
 appendFileSync(p,d,o){taskSync('fs.write',[name(p),o?.flag??'a',creationMode(o?.mode,0o666)],toBytes(d,o))},
 statSync(p,o){return statPathSync('stat',p,o)},
 lstatSync(p,o){return statPathSync('lstat',p,o)},
 mkdirSync(p,o){return s('mkdir',p,...mkdirOptions(o))??undefined},
 readdirSync(p,o){
  const options=directoryOptions(o),path=boundPath(p);
  const opts=readdirOptions(options);
  if(opts.withFileTypes&&!opts.recursive)return typedListing(path,opts,false);
  return listing(path.parent,namedSync('readdir',path.base,opts.recursive),opts);
 },
 opendirSync(p,o){
  const root=boundPath(p),opts=dirOptions(directoryOptions(o,true));
  return openDirectory(root,namedSync('readdir',root.base,opts.recursive),opts);
 },
 realpathSync(p,o){return syncPathResult('realpath',p,o)},
 truncateSync(p,len=0){s('truncate',p,lengthOption(len))},
 rmSync,
 copyFileSync(p,q,mode){return copySync(...copyArgs(p,q,mode))},
 mkdtempSync(prefix,o){return createTempSync(tempRequest(prefix,o)).path},
 unlinkSync(p){p=name(p);s('unlink',p);watches.noteUnlink(p)},rmdirSync,renameSync(p,q){s('rename',name(p,'oldPath'),name(q,'newPath'))},
 accessSync(p,mode){s('access',p,accessMode(mode))},
 existsSync(p){
  try{s('access',p);return true}catch(e){
   if(!warnedExists&&e.code==='ERR_INVALID_ARG_TYPE'){
    warnedExists=true;
    process.emitWarning('Passing invalid argument types to fs.existsSync is deprecated','DeprecationWarning','DEP0187');
   }
   return false;
  }
 },
};
const promises={
 async link(existing,path){await a('link',...linkArgs(existing,path))},
 async symlink(target,path,type){await a('symlink',...symlinkArgs(target,path,type))},
 async readlink(path,options){return asyncPathResult('readlink',path,options,'oldPath')},
 async chown(path,uid,gid){await a('chown',name(path),...ownership(uid,gid))},
 async lchown(path,uid,gid){await a('lchown',name(path),...ownership(uid,gid))},
 async statfs(p,o){
  const path=name(p),bigint=o?.bigint===true;
  return statfsCounters(await namedAsync('statfs',path),bigint);
 },
 async utimes(p,at,mt){await a('utimes',p,timestamp(at),timestamp(mt))},
 async lutimes(p,at,mt){await a('lutimes',p,timestamp(at),timestamp(mt))},
 async chmod(p,mode){await a('chmod',p,permissions(mode))},
 async readFile(p,o){
  p=name(p);
  const signal=o?.signal;
  abort(signal);
  let data;
  try{data=await taskAsync('fs.read',[p],undefined,signal?()=>abort(signal):undefined)}
  catch(error){throw decorate(error,'read',p)}
  abort(signal);
  return output(data,o);
 },
 async writeFile(p,d,o){
  p=name(p);
  const request=[p,o?.flag??'w',creationMode(o?.mode,0o666)];
  const signal=o?.signal;
  // The bridge captures an immediate request synchronously, including when
  // it has to queue the bytes. Do not retain caller memory across an await.
  const direct=!signal&&(typeof d==='string'||ArrayBuffer.isView(d));
  const data=direct?toBytes(d,o):await gather(d,o);
  abort(signal);
  // A queued write can outlive its signal while awaiting a native slot.
  try{await taskAsync('fs.write',request,data,()=>abort(signal))}catch(e){throw decorate(e,'write',p)}
  abort(signal);
 },
 async appendFile(p,d,o){return promises.writeFile(p,d,{...(typeof o==='string'?{encoding:o}:o),flag:o?.flag??'a'})},
 stat(p,o){return statAsync('stat',p,o)},lstat(p,o){return statAsync('lstat',p,o)},
 async mkdir(p,o){return (await a('mkdir',name(p),...mkdirOptions(o,true)))??undefined},
 async readdir(p,o){
  const opts=readdirOptions(directoryOptions(o,true),true);
  return readDirectory(boundPath(p),opts,true);
 },
 async opendir(p,o){return openDirectoryAsync(boundPath(p),directoryOptions(o,true))},
 async realpath(p,o){return asyncPathResult('realpath',p,o)},
 async truncate(p,len=0){await a('truncate',p,lengthOption(len))},
 async rm(p,o){return remove(name(p),validateRmOptions(o))},
 async copyFile(p,q,mode){return copyAsync(...copyArgs(p,q,mode))},
 async mkdtemp(prefix,o){return (await createTemp(tempRequest(prefix,o))).path},
 async unlink(p){p=name(p);await a('unlink',p);watches.noteUnlink(p)},rmdir,async rename(p,q){await a('rename',name(p,'oldPath'),name(q,'newPath'))},
 async access(p,mode){
  // Capture the public API frame here, before the native task loses the JS stack.
  const callsite=new Error().stack?.split('\n')[0]?.split('@').at(-1);
  try{await a('access',p,accessMode(mode))}
  catch(error){
   if(callsite)error.stack+=String.fromCharCode(10)+'    at async Object.access ('+callsite+')';
   throw error;
  }
 }
};
for(const k of Object.keys(promises))fs[k]=(...args)=>{const cb=args.pop();if(['opendir','mkdir','mkdtemp','unlink','rmdir'].includes(k)){
   if(typeof cb!=='function')throw require('./module-errors.ts').invalidType('callback','function',cb);
   if(k==='mkdir'){
     const options=mkdirOptions(args[1]),path=name(args[0]);
     return wrap(()=>a('mkdir',path,...options).then(value=>value??undefined),cb);
   }
   if(k==='rmdir')args[1]=validateRmdirOptions(args[1]);
   if(k==='opendir'){
     const root=boundPath(args[0]);
     const options=directoryOptions(args[1],true);
     return wrap(()=>openDirectoryAsync(root,options),cb);
   }
   if(k==='mkdtemp'){
     const request=tempRequest(args[0],args[1]);
     return wrap(()=>createTemp(request).then(result=>result.path),cb);
   }
   name(args[0]);
  }
  if(k==='rm'){
    const path=name(args[0]);
    const options=validateRmOptions(args[1]);
    return wrap(()=>remove(path,options),cb,true);
  }
  if(k==='truncate'){
   const len=typeof cb==='function'?args[1]:cb;
   lengthOption(len);
   name(args[0]);
  }
  if(k==='readdir'){
    if(typeof cb!=='function')throw require('./module-errors.ts').invalidType('callback','function',cb);
    const options=directoryOptions(args[1]),path=boundPath(args[0]);
    const opts=readdirOptions(options);
    return wrap(()=>readDirectory(path,opts),cb);
  }
  if(k==='realpath')return wrap(()=>asyncPathResult(k,args[0],args[1]),cb);
  if(['chmod','utimes','lutimes'].includes(k))name(args[0]);
  if(k==='copyFile'){
    const params=copyArgs(...args);
    return wrap(()=>copyAsync(...params),cb,true);
  }
  if(k==='statfs'||k==='stat'||k==='lstat')name(args[0]);wrap(()=>promises[k](...args),cb,['utimes','lutimes','chmod','writeFile','appendFile','copyFile','truncate','unlink','rmdir','rename','access'].includes(k))};
// The Linux reference exposes undefined callback/sync lchmod properties.
promises.lchmod=async()=>{throw Object.assign(Error('The lchmod() method is not implemented'),{code:'ERR_METHOD_NOT_IMPLEMENTED'})};
for(const op of ['chown','lchown'])fs[op]=(path,uid,gid,cb)=>{
 const p=name(path),ids=ownership(uid,gid);
 wrap(()=>a(op,p,...ids),cb,true);
};
fs.link=(existing,path,cb)=>{
 const args=linkArgs(existing,path);
 wrap(()=>a('link',...args),cb,true);
};
fs.symlink=(target,path,type,cb)=>{
 if(typeof type==='function'){cb=type;type=undefined}
 const args=symlinkArgs(target,path,type);
 wrap(()=>a('symlink',...args),cb,true);
};
fs.readlink=(path,options,cb)=>{
 if(typeof options==='function'){cb=options;options=undefined}
 wrap(()=>asyncPathResult('readlink',path,options),cb);
};
fs.access=(p,mode,cb)=>{
 if(typeof mode==='function'){cb=mode;mode=undefined}
 const path=name(p),mask=accessMode(mode);
 wrap(()=>a('access',path,mask),cb,true);
};
fs.rename=(p,q,cb)=>{
 const from=name(p,'oldPath'),to=name(q,'newPath');
 wrap(()=>a('rename',from,to),cb,true);
};
promises.mkdtempDisposable=async(prefix,options)=>{
 const {path,target,identity}=await createTemp(tempRequest(prefix,options),true);
 let pending;
 const remove=()=>pending??=namedAsync('rm',target,true,true,identity)
   .then(()=>undefined,error=>{pending=undefined;throw error});
 return {__proto__:null,path,remove,[Symbol.asyncDispose]:remove};
};
fs.exists=(p,cb)=>{
  if(typeof cb!=='function')throw require('./module-errors.ts').invalidType('callback','function',cb);
  // wrap passes two arguments on success and only the rejection on failure.
  wrap(()=>promises.access(p),(...args)=>cb(args.length===2),false);
};
// Unlike the error-first Node callbacks, exists reports a single boolean.
Object.defineProperty(fs.exists,require("util").promisify.custom,{
  value: path=>new Promise(resolve=>fs.exists(path,resolve))
});
// The JS variants report the first failing lstat. The native and
// promise variants surface realpath errors for the requested path.
function* missingPrefixes(target,error){
  if(typeof target!=='string'||!['ENOENT','ENOTDIR'].includes(error.code))throw error;
  const absolute=require('path').resolve(target);
  let pos=0;
  while(pos<absolute.length){
    let end=absolute.indexOf('/',pos+1);
    if(end===-1)end=absolute.length;
    yield absolute.slice(0,end);
    pos=end;
  }
}
function legacyTarget(path){
  const target=name(path);
  // The JS realpath walk starts at cwd for the empty input. Bind its
  // diagnostic lstat walk to the same cwd, including virtual root.
  if(target==='')return process.cwd();
  return typeof target==='string'&&!target.startsWith('/')?'/'+target:target;
}
function legacyRealpathSync(path, options) {
  const enc=directoryOptions(options).encoding;
  const target=legacyTarget(path);
  try { return pathResult(namedSync('realpath',target),enc); } catch (error) {
    for(const candidate of missingPrefixes(target,error))fs.lstatSync(candidate);
    throw error;
  }
}
function legacyRealpath(path, options, callback) {
  if (typeof options === 'function') { callback = options; options = undefined; }
  const enc=directoryOptions(options).encoding;
  const target=legacyTarget(path);
  return wrap(async()=>{
    try{return pathResult(await namedAsync('realpath',target),enc)}
    catch(error){
      for(const candidate of missingPrefixes(target,error))await promises.lstat(candidate);
      throw error;
    }
  },callback,false);
}
const nativeRealpathSync=fs.realpathSync;
const nativeRealpath=fs.realpath;
fs.realpathSync=legacyRealpathSync;
fs.realpath=legacyRealpath;
fs.realpathSync.native=nativeRealpathSync;
fs.realpath.native=nativeRealpath;
fs.promises=promises;
fs.openAsBlob=(path,options)=>require('./file-blob.ts').openAsBlob(fs,()=>absoluteName(name(path)),options);
require('./fs-handles.cjs')(fs,promises,Stats,name,decorate,output,gather,abort);
const watches = require('./fs-watch.ts');
// Keep raw bytes for unknown directory entries until lstat has resolved
// their type. Reuse the same scoped provider as a direct metadata lookup.
const binding=fs[Symbol.for('cavetto.fs.binding')];
binding.BigIntStats=BigIntStats;
const {createDirents,joinPath}=require('./fs-dirents.cjs');
const {getDirent,getDirents}=createDirents(fs,Dirent);
Object.assign(binding,{getDirent,getDirents});
binding.readdir=function(path,enc,withTypes,req){
 function pack(entries){
   entries=orderedEntries(entries);
   const names=entries.map(e=>e.nameBytes?Buffer.from(e.nameBytes,'base64'):e.name);
   if(!withTypes)return names.map(n=>encoded(n,enc));
   return [names,entries.map(e=>e.file?1:e.directory?2:e.symlink?3:e.socket?5:0)];
 }
 if(!req)return pack(s('readdir',path,false));
 finishRequest(a('readdir',path,false).then(pack),value=>req.oncomplete(null,value),error=>req.oncomplete(error));
};
async function readDirectory(path,options,stack=false){
 if(options.withFileTypes&&!options.recursive)return typedListing(path,options,true);
 return listing(path.parent,await namedAsync('readdir',path.base,options.recursive),options,stack);
}
function typedListing({parent,lookup},options,asyncMode){
 const enc=encoding(options);
 const encode=leaf=>encoded(leaf,options);
 if(!asyncMode){
   let entries;
   try{entries=binding.readdir(lookup,enc,true)}
   catch(error){throw decorate(error,'readdir',parent)}
   return getDirents(parent,entries,null,encode,lookup);
 }
 return new Promise((resolve,reject)=>binding.readdir(lookup,enc,true,{
   oncomplete(error,value){
     if(error)return reject(decorate(error,'readdir',parent));
     getDirents(parent,value,(err,entries)=>err?reject(err):resolve(entries),encode,lookup);
   }
 }));
}
const polling=watches.polling(fs,bigint=>Stats.fromMetadata(0,{bigint}));
fs.watchFile=(path,options,listener)=>polling.watchFile(name(path),options,listener);
fs.unwatchFile=(path,listener)=>polling.unwatchFile(name(path),listener);
fs.watch = (path, options, listener) => watches.watch(name(path), options, listener);
promises.watch = (path, options) => watches.changes(()=>name(path), options);
promises.constants=fs.constants;
for(const key of ['F_OK','R_OK','W_OK','X_OK'])Object.defineProperty(fs,key,{get(){return legacyConstant(key)},enumerable:true});
fs.FileReadStream=fs.ReadStream;
fs.FileWriteStream=fs.WriteStream;
fs.mkdtempDisposableSync=(prefix,options)=>{
 const {path,target,identity}=createTempSync(tempRequest(prefix,options),true);
 let removed=false;
 function remove(){
  if(removed)return;
  namedSync('rm',target,true,true,identity);
  removed=true;
 }
 return {path,remove,[Symbol.dispose]:remove};
};
module.exports=fs;

const tree=require('./fs-tree.ts').tree(fs,promises,name,{
 paths:copyPaths,
 sync:(src,dest,...args)=>s('copyLink',src,name(dest),...args,creationMode(undefined,0o777)),
 async:(src,dest,...args)=>a('copyLink',src,name(dest),...args,creationMode(undefined,0o777)),
 syncFile:(src,dest,mode,source,preserve,replace)=>copySync(src,dest,copyOptions(mode),source,preserve,replace),
 asyncFile:(src,dest,mode,source,preserve,replace)=>copyAsync(src,dest,copyOptions(mode),source,preserve,replace),
},(stats,parent,leaf)=>new Dirent(stats,parent,leaf));
fs.cpSync=tree.cpSync;
fs.globSync=tree.globSync;
promises.cp=tree.cp;
promises.glob=tree.glob;
fs.cp=(src,dest,options,callback)=>{
 if(typeof options==='function'){callback=options;options=undefined}
 const checked=tree.normalizeCopy(options);
 wrap(()=>tree.cpValidated(src,dest,checked),callback,true);
};
fs.glob=(pattern,options,callback)=>{
 if(typeof options==='function'){callback=options;options=undefined}
 wrap(()=>tree.collectGlob(pattern,options),callback);
};
fs.Utf8Stream=require("./vendor/node/fast-utf8-stream.js");
Object.defineProperty(fs.Utf8Stream,"name",{value:"Utf8Stream",configurable:true});
