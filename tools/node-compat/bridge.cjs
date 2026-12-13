// Capture the trusted Core bindings once. Only Node-level APIs are exported.
const control=globalThis.__cavettoNodeControl,write=globalThis.__cavettoNodeWrite,read=globalThis.__cavettoNodeRead,task=globalThis.__cavettoNodeTask;
delete globalThis.__cavettoNodeControl;delete globalThis.__cavettoNodeWrite;delete globalThis.__cavettoNodeRead;delete globalThis.__cavettoNodeTask;
function result(r){if(r.error){const e=new Error(r.error);e.code=/^([A-Z0-9_]+):/.exec(r.error)?.[1]||'EIO';throw e;}return r.ok}
const rpc=(op,...args)=>result(control(JSON.stringify([op,args])));
const tasks=new Map();
function decodeTask(id,r){const v=result(r);if(v.bytes===null)return v.value;const data=read(id,v.bytes,true);if(data===null)throw Object.assign(Error('EACCES: task data unavailable'),{code:'EACCES'});return data;}
function taskSync(op,args,input){const id=next++;return decodeTask(id,task(JSON.stringify({id,op,args,async:false}),input||new Uint8Array()));}
function taskAsync(op,args,input){const id=next++;return new Promise((resolve,reject)=>{try{result(task(JSON.stringify({id,op,args,async:true}),input||new Uint8Array()));tasks.set(id,{resolve,reject});}catch(e){reject(e)}});}

const timers=new Map(),sockets=new Map();let next=1000000;
function timer(fn,ms=1,repeat=false,args=[]){if(typeof fn!=='function')throw TypeError('callback must be a function');ms=Math.trunc(+ms)||1;ms=ms>0&&ms<=2147483647?ms:1;const id=next++;
 const t={id,fn,args,repeat,ms,ref(){return this},unref(){return this},hasRef(){return true},refresh(){rpc('clear',id);timers.set(id,t);rpc('timer',id,ms,repeat);return this},[Symbol.toPrimitive](){return id}};
 if(!rpc('timer',id,ms,repeat))throw Error('timer budget');timers.set(id,t);return t;}
function clear(t){const id=typeof t==='object'?t?.id:+t;if(timers.delete(id))rpc('clear',id)}
function pump(){for(const [kind,id,value] of rpc('poll')){
 if(kind==='task'){const t=tasks.get(id);if(t){tasks.delete(id);try{t.resolve(decodeTask(id,value))}catch(e){t.reject(e)}}continue}
 if(kind==='timer'){const t=timers.get(id);if(t){if(!t.repeat)clear(t);t.fn(...t.args)}continue}
 const s=sockets.get(id);if(!s)continue;
 if(kind==='data'){const data=read(id,value);if(data!==null)s.hostData(data)}
 else if(kind==='connect')s.hostConnected(value);
 else if(kind==='write')s.hostWritten(value);
 else if(kind==='end')s.push(null);
 else if(kind==='close'){sockets.delete(id);s.hostClosed(value)}
 }}
Object.defineProperty(globalThis,'__cavettoNodePump',{value:pump,writable:false,configurable:false});
module.exports={rpc,write,timer,clear,sockets,taskSync,taskAsync,nextId:()=>next++};
