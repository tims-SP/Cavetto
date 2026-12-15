// Narrow harness adapter, not a Node API polyfill. Unknown helpers fail
// explicitly; mustCall/exit assertions are checked after native quiescence.
const assert=require('assert');
const counters=[],exits=[];
function unsupported(name){throw Object.assign(Error('official harness helper not implemented: '+name),{code:'HARNESS_UNSUPPORTED'})}
function must(fn,count,atLeast=false){
 if(typeof fn==='number'){count=fn;fn=undefined}
 fn=fn||(()=>{});count=count===undefined?1:count;
 const c={expected:count,actual:0,atLeast};counters.push(c);
 return function(...args){c.actual++;return fn.apply(this,args)};
}
const platform=process.env.BENCH_TEST_PLATFORM||'linux';
const common={
 mustCall:must,mustCallAtLeast:(fn,n)=>must(fn,n,true),
 mustNotCall:(msg)=>()=>{throw Error(msg||'mustNotCall callback invoked')},
 mustSucceed:(fn,n)=>must(function(e,...args){assert.ifError(e);return fn?.apply(this,args)},n),
 expectsError:(expected)=>must(e=>assert.throws(()=>{throw e},expected)),
 skip:reason=>{throw Object.assign(Error(String(reason)),{code:'HARNESS_SKIP'})},
 isWindows:platform==='win32',isLinux:platform==='linux',isMacOS:platform==='darwin',
 isAIX:false,isIBMi:false,isFreeBSD:false,isOpenBSD:false,isSunOS:false,isMainThread:true,
 hasCrypto:true,
 inspect:require('util').inspect
};
const strict=new Proxy(common,{get(o,k){if(k in o)return o[k];return unsupported(String(k))}});
function state(v){cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]))}
function init(fixtures,sourceName,sourceBytes){
 cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
 const fs=require('fs');
 fs.mkdirSync('/official-source',{recursive:true});fs.writeFileSync('/official-source/'+sourceName,Buffer.from(sourceBytes,'base64'));
 for(const [name,data]of Object.entries(fixtures)){const path='/official-fixtures/'+name;fs.mkdirSync(require('path').dirname(path),{recursive:true});fs.writeFileSync(path,Buffer.from(data,'base64'))}
 process.on=(name,fn)=>{if(name==='exit'){exits.push(fn);return process}return unsupported('process.on('+name+')')};
 process.once=(name,fn)=>process.on(name,fn);
}
function finish(){
 for(const c of counters) if(c.atLeast?c.actual<c.expected:c.actual!==c.expected)throw Error('mustCall expected '+c.expected+' actual '+c.actual);
 for(const fn of exits)fn(0);
 state({status:'PASS',verdict:'PASS',must_calls:counters.length});
}
function fail(e){if(e?.code==='HARNESS_SKIP')state({status:'PASS',verdict:'SKIP',reason:String(e)});else state({status:'FAIL',verdict:e?.code==='HARNESS_UNSUPPORTED'?'HARNESS_UNSUPPORTED':'FAIL',error:String(e),stack:e?.stack})}
function bodyDone(){globalThis.__cavettoReceive=()=>{try{finish()}catch(e){fail(e)}return JSON.stringify({accepted:true})};state({status:'OFFICIAL_BODY_DONE'})}
module.exports={common:strict,init,bodyDone,fail};
