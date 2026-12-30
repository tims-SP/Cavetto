// Capture the trusted Core bindings once. Only Node-level APIs are exported.
const context=require("./async-context.cjs");
const control=globalThis.__cavettoNodeControl,write=globalThis.__cavettoNodeWrite,read=globalThis.__cavettoNodeRead,task=globalThis.__cavettoNodeTask,crypto=globalThis.__cavettoNodeCrypto;
delete globalThis.__cavettoNodeControl;delete globalThis.__cavettoNodeWrite;delete globalThis.__cavettoNodeRead;delete globalThis.__cavettoNodeTask;delete globalThis.__cavettoNodeCrypto;
function result(r){if(r.error){const e=new Error(r.error);e.code=/^([A-Z0-9_]+):/.exec(r.error)?.[1]||'EIO';throw e;}return r.ok}
const rpc=(op,...args)=>result(control(JSON.stringify([op,args])));
const tasks=new Map();
function decodeTask(id,r,op){
 const v=result(r);
 if(v.bytes===null)return v.value;
 const data=read(id,v.bytes,true);
 if(data===null)throw Object.assign(Error('EACCES: task data unavailable'),{code:'EACCES'});
 if(op==='zlib.stream.write'&&typeof v.value==='number')return {bytes:data,consumed:v.value};
 return data;
}
function taskSync(op,args,input){const id=next++;return decodeTask(id,task(JSON.stringify({id,op,args,async:false}),input||new Uint8Array()),op);}
const fileQueue=new (require("./file-queue.ts").FileQueue)();
function taskAsync(op,args,input,beforeStart){
 const id=next++;
 return new Promise((resolve,reject)=>{
  const header=JSON.stringify({id,op,args,async:true});
  const bytes=input||new Uint8Array();
  function start(header,bytes){
    beforeStart?.();
    result(task(header,bytes));
    tasks.set(id,{resolve,reject,op});
  }
  if (op === "fs.fd.writeFile" && typeof input === "function") {
    fileQueue.prepareWrite({id,op,fd:args[0],header,start,reject}, input).catch(reject);
  } else if(op.startsWith("fs."))fileQueue.submit({id,op,fd:op.startsWith("fs.fd.")?args[0]:undefined,header,bytes,start,reject});
  else start(header,bytes);
 });
}

const zero=new Uint8Array();
function cryptoSync(op,args=[],a=zero,b=zero,c=zero,d=zero){const r=crypto(JSON.stringify({op,args}),a,b,c,d);return r instanceof Uint8Array?r:result(r)}
function cryptoAsync(op,args=[],a=zero,b=zero,c=zero,d=zero){const id=next++;return new Promise((resolve,reject)=>{try{result(crypto(JSON.stringify({id,op,args,async:true}),a,b,c,d));tasks.set(id,{resolve,reject});}catch(e){reject(e)}});}
function cryptoKeyAsync(key,usage,op,args=[],a=zero,b=zero,c=zero,d=zero,derive=null){const id=next++;return new Promise((resolve,reject)=>{try{result(crypto(JSON.stringify({id,op,args,async:true,key,usage,derive}),a,b,c,d));tasks.set(id,{resolve,reject});}catch(e){reject(e)}});}

const sockets=new Map(),servers=new Map(),responses=new Map();let next=1000000;
const {timer, clear, fire, activeTimers, flushDue}=require("./timer-handles.ts").createTimers(rpc, () => next++);
const workerEvents = new Map();
// A suspended poll can already own older packets. A synchronous port read
// may not leapfrog them, including when a timer yields mid-batch.
const pendingWorkerFrames = new Map();
const clusterEvents=new Map();
const childEvents=new Map();
const iterations=new Set();
const {dispatchUncaught} = require("./exception-capture.ts");
const deferredTimers=new Set();
// A suspended batch keeps its original poll boundary and timer cutoff.
// Only a yielded callback asks the host for another microtask checkpoint.
let batch;
function pump(standalone){
 const current=batch || dispatchBatch(standalone);
 batch=undefined;
 const step=current.next();
 if(step.done)return step.value;
 batch=current;
 return true;
}
function* dispatchBatch(standalone){
 for(const sample of iterations)sample();
 const events=rpc('poll');
 // Materialize native clones before callbacks or timer yields can start
 // another poll. This includes final messages batched with worker exit.
 for(let i=0;i<events.length;i++){
   const event=events[i];
   if(event[0]!=='worker')continue;
   pendingWorkerFrames.set(event[1],(pendingWorkerFrames.get(event[1])||0)+1);
   const port=event[2][0]==='port_clone';
   if(!port&&event[2][0]!=='clone')continue;
   const id=event[1],frame=event[2];
   try{
     frame[1]=control('["worker_take_clone",[]]',id,frame[1]);
     frame[0]=port?'port':'message';
   }catch(error){
     frame[0]='messageerror';
     frame[1]=error;
   }
 }
 let timerPhase=false;
 // Preserve pending unref notifications if beforeExit schedules new work.
 // A last I/O completion can be ready even when the reference count is zero.
 if(standalone===true && events.every(([kind])=>kind==='timer')){
   for(const [,id] of events)deferredTimers.add(id);
   return "idle";
 }
 if(deferredTimers.size){
   for(const [kind,id] of events)if(kind==='timer')deferredTimers.delete(id);
   events.unshift(...Array.from(deferredTimers,id=>['timer',id]));
   deferredTimers.clear();
 }
 // Rust has already removed terminal request slots while building the
 // batch. Do not allow an earlier write ack to start a new write on one.
 for(const [kind,id] of events){if(kind==='http_done'){const res=responses.get(id);if(res)res._nativeClosed=true}}
 for(const [kind,id,value,local] of events){
 try {
 if(kind==='cluster'){clusterEvents.get(id)?.(value);continue}
 if(kind==='child'){const finish=childEvents.get(id);childEvents.delete(id);finish?.(value);continue}
 if(kind==='worker'){
   const left=pendingWorkerFrames.get(id)-1;
   if(left)pendingWorkerFrames.set(id,left);
   else pendingWorkerFrames.delete(id);
   // A later timer may suspend the batch. Release the pump's reference to
   // the delivered graph immediately, even when the listener throws.
   try{workerEvents.get(id)?.(value[0],value[1])}finally{value[1]=undefined}
   continue;
 }
 if(kind==='task'){const t=tasks.get(id);if(t){tasks.delete(id);try{t.resolve(decodeTask(id,value,t.op))}catch(e){t.reject(e)}finally{if(t.op?.startsWith("fs."))fileQueue.complete(id)}}continue}
 if(kind==='timer'){
   // Freeze the cutoff once per poll. Nested timers belong to the next turn.
   if(!timerPhase){timerPhase=true;yield* flushDue();}
   yield* fire(id);continue;
 }
 if(kind==='sigint'){process.emit('SIGINT','SIGINT',2);continue}
 if(kind==='tcp_accept'){const server=servers.get(value.server);if(server)server._accept(id,value);else rpc('command',id,'close');continue}
 if(kind==='tls_trace'){process.stderr.write(value);continue}
 if(kind==='tls_raw'){
  const server=servers.get(id);
  if(server)server._rawConnection(value);else rpc('tls_raw',value.rawToken,false);
  continue;
 }
 if(kind==='tls_raw_closed'){servers.get(id)?._rawClosed(value);continue}
 if(kind==='tls_hello'){const server=servers.get(id);if(server)server._tlsHello(value);else rpc("tls_hello_reply",value.token,-1,null);continue}
 if(kind==='tls_hello_failed'){servers.get(id)?._tlsHelloFailed(value);continue}
 if(kind==='http_connection'){servers.get(id)?._connected(...value);continue}
 if(kind==='http2_control'){servers.get(id)?._http2Control(...value);continue}
 if(kind==='http_disconnected'){servers.get(id)?._disconnected(value);continue}
 if(kind==='http_request'){const server=servers.get(value.server);if(server)server._request(id,value);else rpc('http_abort',id);continue}
 if(kind==='http_trailers'){
   const req=responses.get(id)?.req;
   if(req){req._receiveTrailers(value.raw);req._sensitiveTrailers=value.sensitive}
   continue
 }
 if(kind==='http_data'){
  const req=responses.get(id)?.req;
  if(!req||req.destroyed)continue;
  if(!value){req.complete=true;req.push(null);continue}
  const data=read(id,value);
  if(!data){req.destroy();continue}
  req.push(Buffer.from(data.buffer,data.byteOffset,data.byteLength));continue
 }
 if(kind==='http_write'){const res=responses.get(id),cb=res?._pending.get(value);if(cb){res._pending.delete(value);cb()}continue}
 if(kind==='http_done'){const res=responses.get(id);responses.delete(id);res?._complete(value);continue}
 if(kind==='listener_closed'){const server=servers.get(id);servers.delete(id);server?._closed();continue}
 const s=sockets.get(id);if(!s)continue;
 const handle=()=>{
 if(kind==='http2')s.hostResponse(value);
 else if(kind==='wire')s.hostWire(value);
 else if(kind==='consumed')s.hostConsumed();
 else if(kind==='packet'){const data=read(id,value[0]);if(data!==null)s.hostData(data,value[1])}
 else if(kind==='data'){const data=read(id,value);if(data!==null)s.hostData(data)}
 else if(kind==='ws_close')s.hostCloseFrame(...value);
 else if(kind==='connect')s.hostConnected(value,local);
 else if(kind==='tls_session'&&!s.destroyed)s._setHostSession(value);
 else if(kind==='write')s.hostWritten(value);
 else if(kind==='end'){
  s.push(null);
  // Deliver EOF even if a rejected peer sent no data and nobody called
  // resume(). Never consume buffered application data on its behalf.
  if(!s.readableLength)s.read(0);
 }
 else if(kind==='close'){sockets.delete(id);s.hostClosed(value)}
 };
 if(s._scope)context.scope(s._scope,handle,undefined,[]);else handle();

 } catch (error) { dispatchUncaught(error); }
 }}
Object.defineProperty(globalThis,'__cavettoNodePump',{value:pump,writable:false,configurable:false});
function workerPacket(request,value,transfer){
 const response=transfer?.length ? control(request,value,undefined,...transfer) : control(request,value);
 if(response===-2) throw Object.assign(new Error("Worker clone packet exceeds its byte budget"),{code:"ENOBUFS"});
 if(response===false) throw new (require("./dom-exception.ts").DomError)("Invalid Worker transfer list","DataCloneError");
 return result(response);
}
/** @param {ArrayBuffer[]} [transfer] */
function receiveWorkerPort(id,port){
 if(!pendingWorkerFrames.has(id))return control('["worker_receive_port",[]]',id,port);
}
function postWorkerMessage(id,value,transfer,port=false){
 return workerPacket(JSON.stringify(["worker_post_clone",port?[id,value[0]]:[id]]),value,transfer);
}
/** @param {ArrayBuffer[]} [transfer] */
function startWorker(id,filename,input,ids,buffers,shareEnv,transfer){
 return workerPacket(JSON.stringify(['worker_start',[id,filename,input,ids,shareEnv]]),buffers,transfer);
}
const watchResources=new Map(), watchTimers=new WeakSet();
function activeResources() {
 const active=Array(fileQueue.pending).fill('FSReqCallback');
 for(const {op} of tasks.values()) {
  if(op?.startsWith('fs.'))active.push('FSReqCallback');
  else if(op?.startsWith('dns.'))active.push(op==='dns.lookup'?'GetAddrInfoReqWrap':'GetNameInfoReqWrap');
  else if(op?.startsWith('zlib.'))active.push('Zlib');
 }
 for(const socket of sockets.values())if(!socket.destroyed)active.push(socket.path?'PipeWrap':'TCPSocketWrap');
 for(const server of servers.values())if(server.listening)active.push(server.path?'PipeServerWrap':'TCPServerWrap');
 for(const child of childEvents.values())if(child.referenced)active.push('ProcessWrap');
 for(const worker of workerEvents.values())if(worker.referenced)active.push('Worker');
 for(const count of watchResources.values())for(let i=0;i<count;i++)active.push('FSEventWrap');
 return active.concat(activeTimers(watchTimers));
}
module.exports={iterations,activeResources,watchResources,watchTimers,childEvents,clusterEvents,workerEvents,startWorker,postWorkerMessage,receiveWorkerPort,rpc,write,read,timer,clear,sockets,servers,responses,taskSync,taskAsync,cryptoSync,cryptoAsync,cryptoKeyAsync,nextId:()=>next++};
