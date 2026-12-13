// Capture the trusted Core bindings once. Only Node-level APIs are exported.
const control=globalThis.__cavettoNodeControl,write=globalThis.__cavettoNodeWrite,read=globalThis.__cavettoNodeRead;
delete globalThis.__cavettoNodeControl;delete globalThis.__cavettoNodeWrite;delete globalThis.__cavettoNodeRead;
const rpc=(op,...args)=>{const r=control(JSON.stringify([op,args]));if(r.error){const e=new Error(r.error);e.code=r.error.startsWith('EACCES')?'EACCES':'EIO';throw e;}return r.ok;};
const timers=new Map(),sockets=new Map();let next=1000000;
function timer(fn,ms=1,repeat=false,args=[]){if(typeof fn!=='function')throw TypeError('callback must be a function');ms=Math.trunc(+ms)||1;ms=ms>0&&ms<=2147483647?ms:1;const id=next++;
 const t={id,fn,args,repeat,ms,ref(){return this},unref(){return this},hasRef(){return true},refresh(){rpc('clear',id);timers.set(id,t);rpc('timer',id,ms,repeat);return this},[Symbol.toPrimitive](){return id}};
 if(!rpc('timer',id,ms,repeat))throw Error('timer budget');timers.set(id,t);return t;}
function clear(t){const id=typeof t==='object'?t?.id:+t;if(timers.delete(id))rpc('clear',id)}
function pump(){for(const [kind,id,value] of rpc('poll')){
 if(kind==='timer'){const t=timers.get(id);if(t){if(!t.repeat)clear(t);t.fn(...t.args)}continue}
 const s=sockets.get(id);if(!s)continue;
 if(kind==='data'){const data=read(id,value);if(data!==null)s.hostData(data)}
 else if(kind==='connect')s.hostConnected(value);
 else if(kind==='write')s.hostWritten(value);
 else if(kind==='end')s.push(null);
 else if(kind==='close'){sockets.delete(id);s.hostClosed(value)}
 }}
Object.defineProperty(globalThis,'__cavettoNodePump',{value:pump,writable:false,configurable:false});
module.exports={rpc,write,timer,clear,sockets,nextId:()=>next++};
