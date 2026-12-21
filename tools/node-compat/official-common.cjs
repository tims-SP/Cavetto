// Narrow harness adapter, not a Node API polyfill. Unknown helpers fail
// explicitly; mustCall/exit assertions are checked after native quiescence.
const assert=require('assert');
const counters=[],exits=[];
function unsupported(name){throw Object.assign(Error('official harness helper not implemented: '+name),{code:'HARNESS_UNSUPPORTED'})}
function must(fn,count,atLeast=false){
 if(typeof fn==='number'){count=fn;fn=undefined}
 fn=fn||(()=>{});count=count===undefined?1:count;
 const c={expected:count,actual:0,atLeast};counters.push(c);
 const wrapped=function(...args){c.actual++;return fn.apply(this,args)};
 Object.defineProperty(wrapped,'length',{value:fn.length,configurable:true});
 return wrapped;
}
const platform=process.env.BENCH_TEST_PLATFORM||'linux';
const immutable=new WeakMap();
function mustNotMutateObjectDeep(value){
 if(value===null||typeof value!=='object')return value;
 if(immutable.has(value))return immutable.get(value);
 const denied=()=>assert.fail('Unexpected mutation of caller options');
 const proxy=new Proxy(value,{
  get:(obj,key,receiver)=>mustNotMutateObjectDeep(Reflect.get(obj,key,receiver)),
  set:denied,deleteProperty:denied,defineProperty:denied,setPrototypeOf:denied,preventExtensions:denied,
 });
 immutable.set(value,proxy);
 return proxy;
}
const expectedWarnings=[],observedWarnings=[];
function expectWarning(type,message,code){
 if(typeof type==='string'){
  if(Array.isArray(message)) {
   if(!message.length)return;
   if(Array.isArray(message[0]))return expectWarning({[type]:message});
   return expectWarning(type,message[0],message[1]);
  }
  expectedWarnings.push({name:type,message,code});
  return;
 }
 for(const [name,entries] of Object.entries(type)){
  if(!Array.isArray(entries)){
   for(const [id,text] of Object.entries(entries))expectWarning(name,text,id);
   continue;
  }
  for(const entry of entries){
   if(Array.isArray(entry))expectWarning(name,...entry);
   else expectWarning(name,entry);
  }
 }
}
const allowedGlobals = new Set();
let checkGlobals = false;
const common={
 getTTYfd(){
  const tty=process.getBuiltinModule("tty");
  const fd=[1,2,4,5].find(tty.isatty);
  if(fd===undefined)throw Error("No terminal attached to the official test");
  return fd;
 },
 spawnPromisified(...args){
  const child_process=process.getBuiltinModule("child_process");
  return new Promise((resolve,reject)=>{
   const child=child_process.spawn(...args);
   const stdout=[],stderr=[];
   child.stdout.on("data",chunk=>stdout.push(chunk));
   child.stderr.on("data",chunk=>stderr.push(chunk));
   child.on("error",reject);
   child.on("close",(code,signal)=>{
    resolve({code,signal,stdout:Buffer.concat(stdout).toString("utf8"),stderr:Buffer.concat(stderr).toString("utf8")});
   });
  });
 },
 isAlive(pid){
  try {process.kill(pid,'SIGCONT');return true} catch {return false}
 },
 localhostIPv4:"127.0.0.1",
 get inFreeBSDJail(){return platform==="freebsd"?unsupported("inFreeBSDJail"):false},
 skipIfSQLiteMissing(){if(!process.getBuiltinModule("node:sqlite")?.DatabaseSync) common.skip("missing SQLite")},
 escapePOSIXShell(cmdParts,...args){
  if(common.isWindows)return [String.raw({raw:cmdParts},...args)];
  const env={...process.env};
  let cmd=cmdParts[0];
  for(let i=0;i<args.length;i++){
   const key='ESCAPED_'+i;
   env[key]=args[i];
   cmd+='${'+key+'}'+cmdParts[i+1];
  }
  return [cmd,{env}];
 },
 allowGlobals(...values){
  if(!checkGlobals)for(const key of Object.keys(globalThis))allowedGlobals.add(globalThis[key]);
  checkGlobals=true;
  for(const value of values)allowedGlobals.add(value);
 },
 get PIPE(){if(platform!=='linux')return unsupported('PIPE');return '/official-tmp/node.sock'},
 expectWarning,
 printSkipMessage(message){console.log('1..0 # Skipped: '+message)},
 mustNotMutateObjectDeep,
 mustCall:must,mustCallAtLeast:(fn,n)=>must(fn,n,true),
 mustNotCall:(msg)=>function mustNotCall(){throw Error(msg||'mustNotCall callback invoked')},
 runWithInvalidFD(fn){
   const fs=process.getBuiltinModule('fs');
   for(let fd=1<<30;fd>0;fd--){
     try{fs.fstatSync(fd)}catch(error){
       if(error.code==='EBADF')return fn(fd);
       throw error;
     }
   }
   throw new Error('No invalid descriptor available');
 },
 mustSucceed:(fn,n)=>must(function(e,...args){assert.ifError(e);return fn?.apply(this,args)},n),
 expectsError:(expected,n)=>must(e=>{assert.throws(()=>{throw e},expected);return true},n),
 getBufferSources(buf){return [...common.getArrayBufferViews(buf),new Uint8Array(buf).buffer]},
 getArrayBufferViews({buffer,byteOffset,byteLength}){
  const types=[Int8Array,Uint8Array,Uint8ClampedArray,Int16Array,Uint16Array,Int32Array,Uint32Array,
    globalThis.Float16Array,Float32Array,Float64Array,BigInt64Array,BigUint64Array,DataView];
  return types.filter(t=>t&&byteLength%(t.BYTES_PER_ELEMENT||1)===0)
    .map(t=>new t(buffer,byteOffset,byteLength/(t.BYTES_PER_ELEMENT||1)));
 },
 // SpiderMonkey contexts have 64 or 128 MiB heaps. The large-memory
 // branch in the upstream helper requires more than 1.75 GiB.
 get enoughTestMem(){
  const contextLimit=128*1024*1024; // upper bound in spidermonkey.rs::JS_NewContext
  return Math.min(contextLimit,process.getBuiltinModule("os").totalmem())>0x70000000;
 },
 skip:reason=>{throw Object.assign(Error(String(reason)),{code:'HARNESS_SKIP'})},
 canCreateSymLink(){
  const fs=process.getBuiltinModule('fs');
  const path='/official-source/link-check';
  try{fs.symlinkSync('target',path);fs.unlinkSync(path);return true}
  catch(e){if(e.code==='EPERM'||e.code==='EACCES')return false;throw e}
 },
 isWindows:platform==='win32',isLinux:platform==='linux',isMacOS:platform==='darwin',
 isAIX:false,isIBMi:false,isFreeBSD:false,isOpenBSD:false,isSunOS:false,isMainThread:true,
 hasIntl:typeof Intl!=="undefined"&&typeof Intl.Collator==="function",hasCrypto:true,hasIPv6:process.env.BENCH_TEST_IPV6==='1',
 platformTimeout:ms=>platform==='aix'||platform==='os400'?ms*(typeof ms==='bigint'?2n:2):ms,
 invalidArgTypeHelper(value){
  if(value==null)return ' Received '+value;
  if(typeof value==='function')return ' Received function '+value.name;
  if(typeof value==='object'&&value.constructor?.name)return ' Received an instance of '+value.constructor.name;
  const displayed=require('util').inspect(value,{colors:false});
  return ' Received type '+typeof value+' ('+(displayed.length>28?displayed.slice(0,25)+'...':displayed)+')';
 },
 inspect:require('util').inspect
};
const strict=new Proxy(common,{get(o,k){if(k in o)return o[k];return unsupported(String(k))}});
function state(v){cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]))}
function init(fixtures,sourceName,sourceBytes,fixtureRoot="/official-fixtures",sourceDir="/official-source"){
 cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
 const fs=process.getBuiltinModule('fs');
 fs.mkdirSync(sourceDir,{recursive:true});fs.writeFileSync(sourceDir+'/'+sourceName,Buffer.from(sourceBytes,'base64'));
 for(const [name,data]of Object.entries(fixtures)){const path=fixtureRoot+'/'+name;fs.mkdirSync(require('path').dirname(path),{recursive:true});fs.writeFileSync(path,Buffer.from(data,'base64'))}
 // Upstream attaches the listener only when common.expectWarning is used.
 process.on('warning',warning=>{
  if(expectedWarnings.length)observedWarnings.push(warning);
  console.warn(warning.name+': '+warning.message);
 });
 // Explicit instance exit stops the pump, so run the same assertions
 // synchronously while the application realm is still available.
 process.on('exit',code=>{
  try { finish(code); } catch(e) { fail(e); }
 });
 const on=process.on.bind(process),once=process.once.bind(process);
 process.on=(name,fn)=>{if(name==='exit'){exits.push(fn);return process}return on(name,fn)};
 process.once=(name,fn)=>name==='exit'?process.on(name,fn):once(name,fn);
}
function finish(code=0,worker=false){
 for(const c of counters) if(c.atLeast?c.actual<c.expected:c.actual!==c.expected)throw Error('mustCall expected '+c.expected+' actual '+c.actual+' (registration '+(counters.indexOf(c)+1)+' of '+counters.length+')');
 for(const fn of exits)fn(code);
 if(expectedWarnings.length||observedWarnings.length){
  for(const {name,message,code} of expectedWarnings){
   const found=observedWarnings.findIndex(w=>w.name===name&&w.code===code&&
    (message instanceof RegExp?message.test(w.message):message===w.message));
   assert.notStrictEqual(found,-1,'Missing warning '+name+' '+code+' '+message);
   observedWarnings.splice(found,1);
  }
  assert.strictEqual(observedWarnings.length,0,'Unexpected warning '+observedWarnings[0]);
 }
 if(checkGlobals)for(const key of Object.keys(globalThis)){
  assert(allowedGlobals.has(globalThis[key]),"Unexpected global: "+key);
 }
 // The primary asserts each cluster worker's actual status (including
 // intentional nonzero exit codes). Counters and exit listeners above
 // still run in every worker.
 if(!process.getBuiltinModule('cluster')?.isWorker)assert.strictEqual(code,0);
 if(!worker)state({status:'PASS',verdict:'PASS',must_calls:counters.length});
}
function fail(e){if(e?.code==='HARNESS_SKIP')state({status:'PASS',verdict:'SKIP',reason:String(e)});else state({status:'FAIL',verdict:e?.code==='HARNESS_UNSUPPORTED'?'HARNESS_UNSUPPORTED':'FAIL',error:String(e),stack:e?.stack})}
function bodyDone(){globalThis.__cavettoReceive=require("./standalone-entry.ts").onIdle;if(checkGlobals)allowedGlobals.add(globalThis.__cavettoReceive);state({status:'OFFICIAL_BODY_DONE'})}
module.exports={common:strict,init,bodyDone,fail,finish};
