const {Duplex}=require('stream');
const {idle}=require('./http-symbols.ts');
const {EventEmitter}=require('events');
const {promisify}=require('util');
const {abortError,addAbortListener}=require('./events.ts');
const {watchAbort}=require('./event-abort-listener.ts');
const {received}=require('./argument-errors.ts');
const {Buffer}=require('buffer');
const b=require('./bridge.cjs'),timers=require('./timers.cjs'),context=require('./async-context.cjs');
const {route}=require('./http-proxy.ts');
const fragment=require('./tls-fragment.ts');
const dc=require('./diagnostics.ts');
const netClientSocketChannel=dc.channel('net.client.socket');
const netServerSocketChannel=dc.channel('net.server.socket');
const netServerListen=dc.tracingChannel('net.server.listen');
const {BlockList,SocketAddress,isIP,isIPv4,isIPv6}=require('./net-address.ts');
const bound=require('./net-bound.ts');
const {BoundSocket}=bound;
const {promises:dns,ADDRCONFIG}=require('./dns.cjs');
function error(reason,code){
 const hostCode = /^(EACCES|ETIMEDOUT|EIO)(?:$|:)/.exec(String(reason))?.[1];
 return Object.assign(new Error(reason), {code: code || hostCode || 'ECONNRESET'});
}
let selectFamily=true,attemptTimeout=250;
function setDefaultAutoSelectFamily(value){
 if(typeof value!=='boolean')throw Object.assign(TypeError('value must be of type boolean'),{code:'ERR_INVALID_ARG_TYPE'});
 selectFamily=value;
}
function checkedAttemptTimeout(value){
 if(typeof value!=='number')throw Object.assign(TypeError('value must be of type number'),{code:'ERR_INVALID_ARG_TYPE'});
 if(!Number.isInteger(value)||value<1||value>2147483647)throw Object.assign(RangeError('value out of range'),{code:'ERR_OUT_OF_RANGE'});
 return Math.max(10,value);
}
function setDefaultAutoSelectFamilyAttemptTimeout(value){
 attemptTimeout=checkedAttemptTimeout(value);
}
function optionType(name,expected,value){
 return Object.assign(TypeError('The "options.'+name+'" property must be '+expected+'. Received '+received(value)),{code:'ERR_INVALID_ARG_TYPE'});
}
function checkSignal(signal){
 if(signal!==undefined&&(!signal||typeof signal.aborted!=='boolean'||typeof signal.addEventListener!=='function'||
    typeof signal.removeEventListener!=='function'))throw optionType('signal','an instance of AbortSignal',signal);
 return signal;
}
function checkList(list){
 if(list!=null&&!BlockList.isBlockList(list))throw optionType('blockList','an instance of net.BlockList',list);
 return list;
}
function portNumber(port){
 if((typeof port!=='number' && typeof port!=='string') || String(port).trim()==='' ||
    !Number.isInteger(+port) || +port<0 || +port>65535)
  throw Object.assign(RangeError('Port should be >= 0 and < 65536. Received '+received(port)+'.'),{code:'ERR_SOCKET_BAD_PORT'});
 return +port+0;
}
function connectFailure(reason,address,port){
 const failure=error(reason||'socket closed');
 const match=/\(os error ([1-9][0-9]*)\)$/.exec(reason);
 if(match&&Number.isSafeInteger(+match[1])){
  const errno=-Number(match[1]);
  const code=require('util').getSystemErrorName(errno);
  if(/^E[A-Z0-9]+$/.test(code))Object.assign(failure,{code,errno});
 }else if(reason==='TCP timeout')failure.code='ETIMEDOUT';
 return Object.assign(failure,{syscall:'connect',address,port});
}
function candidates(socket,host,port,value,all,current){
 const rows=Array.isArray(value)?value:[value];
 if(!rows.length)throw error('No addresses returned by lookup','ENOTFOUND');
 const preferred=[],alternate=[],seen=new Set();
 let firstError;
 for(const row of rows){
  const {address,family}=row??{};
  if(!current())return [];
  socket.emit('lookup',null,address,family,host);
  if(!current())return [];
  const actual=isIP(address);
  if(!actual||actual!==family){
   firstError??=!actual?
    Object.assign(TypeError('Invalid IP address: '+address),{code:'ERR_INVALID_IP_ADDRESS'}):
    Object.assign(RangeError('Invalid address family: '+family+' '+host+':'+port),{code:'ERR_INVALID_ADDRESS_FAMILY',host,port});
   if(!all)throw firstError;
   continue;
  }
  if(!all)return [{address,family}];
  if(seen.has(address))continue;
  seen.add(address);
  const group=!preferred.length||preferred[0].family===family?preferred:alternate;
  group.push({address,family});
 }
 if(!preferred.length)throw firstError;
 const ordered=[];
 for(let i=0;i<preferred.length||i<alternate.length;i++){
  if(i<preferred.length)ordered.push(preferred[i]);
  if(i<alternate.length)ordered.push(alternate[i]);
 }
 return ordered;
}
// For plain TCP, keep the existing write barrier until one candidate
// actually connects. Never replay a write or switch peers after connect.
function connectCandidates(socket,attempt,rows,start,current,timeout){
 const {promise,resolve,reject}=Promise.withResolvers();
 const errors=[];
 let index=0,timer;
 const clear=()=>{
  if(timer)timers.clearTimeout(timer);
  timer=undefined;
 };
 attempt.finish=()=>{
  clear();
  attempt.next=attempt.finish=undefined;
  resolve();
 };
 const next=(failure,canceled=false)=>{
  clear();
  if(failure){
   // Revocation closes the entire connection attempt, including retries.
   if(failure.code==='EACCES')return reject(failure);
   errors.push(failure);
  }
  while(!canceled&&current()&&index<rows.length){
   const {address,family}=rows[index++];
   try{start(address,family)}
   catch(e){
    if(!current())return;
    // A denied candidate cannot grant access to any other address.
    // Every subsequent candidate must pass the same native dial gate.
    if(!['EACCES','ERR_IP_BLOCKED','EADDRNOTAVAIL','EADDRINUSE'].includes(e.code))return reject(e);
    errors.push(e);
    continue;
   }
   if(!current()||index===rows.length)return;
   const id=socket._id;
   try{
    timer=timers.setTimeout(()=>{
     if(!current()||socket._id!==id||!socket.connecting)return;
     timer=undefined;
     socket._id=null;
     b.sockets.delete(id);
     try{
      b.rpc('command',id,'close');
      socket.emit('connectionAttemptTimeout',address,attempt.port,family);
     }catch(err){return reject(err)}
     if(current())next(connectFailure('TCP timeout',address,attempt.port));
    },timeout).unref();
   }catch(err){reject(err)}
   return;
  }
  if(current())reject(Object.assign(new AggregateError(errors,errors[0].message),{code:errors[0].code}));
 };
 attempt.next=next;
 next();
 return promise;
}
function writeAfterFIN(data,encoding,callback){
 if(!this.writableEnded)return Duplex.prototype.write.call(this,data,encoding,callback);
 const err=error('This socket has been ended by the other party','EPIPE');
 const done=typeof encoding==='function'?encoding:callback;
 if(typeof done==='function')process.nextTick(done,err);
 this.destroy(err);
 return false;
}
function onReadableStreamEnd(){
 if(!this.allowHalfOpen)this.write=writeAfterFIN;
 if(this[idle])this.destroy();
}
// Until a server commits an accepted socket, destruction must not wait
// for a TLS close_notify acknowledgement on a partially installed id.
const accepting=new WeakMap();
class Socket extends Duplex{
 #attempt;
 #pendingWrite;
 #signal;
 #connectSetup=false;
 #onread;
 #readFrame;
 #readRequested=false;
 #readBusy=false;
 #readGeneration=0;
 #readPaused=false;
 constructor(opts={}){
  super({allowHalfOpen:!!opts.allowHalfOpen,autoDestroy:true,highWaterMark:opts.highWaterMark,readableHighWaterMark:opts.readableHighWaterMark,writableHighWaterMark:opts.writableHighWaterMark});
  if(b.clusterEvents.has(0) && Number.isInteger(opts.fd) && opts.fd>=4){
   return require('./cluster-pipe.ts').openPipe(0,opts.fd);
  }
  this.#signal=checkSignal(opts.signal);
  if(opts.blockList!=null)this.blockList=checkList(opts.blockList);
  const onread=opts.onread;
  if(onread!==null&&typeof onread==='object'){
   const {buffer,callback}=onread;
   if((buffer instanceof Uint8Array||typeof buffer==='function')&&typeof callback==='function'){
    const generate=typeof buffer==='function'?buffer:null;
    this.#onread={buffer:generate?null:buffer,generate,callback};
   }
  }
  this._scope=context.snapshot();
  this._id=null;
  this.connecting=false;
  this.on('end',onReadableStreamEnd);
  this._local=null;
  this._peer=null;
  this._wantRead=false;
  this._writes=new Map();
  this._timeout=null;
  this._timeoutMs=0;
  this._bytesRead=0;
  this._bytesWritten=0;
  this._inFlight=0;
  this._unref=false;
  this._pipe=false;
  const handle=opts.handle;
  if(handle==null){
   this._noDelay=opts.noDelay;
   if(opts.keepAlive)this.setKeepAlive(true,opts.keepAliveInitialDelay);
   return;
  }
  if(!(handle instanceof BoundSocket))throw optionType('handle','an instance of net.BoundSocket',handle);
  const noDelay=opts.noDelay,keepAlive=opts.keepAlive;
  const initialDelay=keepAlive?opts.keepAliveInitialDelay:undefined;
  if(this.destroyed)throw error('Socket is closed','ERR_SOCKET_CLOSED');
  try{
   const {address}=bound.transfer(handle,this);
   this._pipe=typeof address==='string';
   this._local=this._pipe?{address}:address;
   this._noDelay=noDelay;
   if(keepAlive)this.setKeepAlive(true,initialDelay);
   if(this.destroyed)bound.release(this);
  }catch(err){
   bound.rollback(this);
   throw err;
  }
 }
 emit(event,...args){
  if(event==='close'&&!args.length)return super.emit(event,!!this._hadError);
  return super.emit(event,...args);
 }
 connect(port,host,cb){
  let o;
  if(port!==null&&typeof port==='object'){o=port;cb=typeof host==='function'?host:cb}
  else if(typeof port==='string'&&!(Number(port)>=0)){o={path:port};cb=typeof host==='function'?host:cb}
  else{o={port,host:typeof host==='string'?host:undefined};cb=typeof host==='function'?host:cb}
  return this._connect(o,null,undefined,null,null,cb);
 }
 _connect(o,name,ca,alpnProtocols=null,session=null,onConnect){
  if(this.#connectSetup)throw error('socket already connected','ERR_SOCKET_ALREADY_BOUND');
  this.#connectSetup=true;
  try{return this.#connect(o,name,ca,alpnProtocols,session,onConnect)}
  finally{this.#connectSetup=false}
 }
 #connect(o,name,ca,alpnProtocols,session,onConnect){
  if(netClientSocketChannel.hasSubscribers){ netClientSocketChannel.publish({socket:this}); }
  const {path,localPort,localAddress,rejectUnauthorized,[route]:proxy}=o;
  const pipe=path!=null;
  const suppliedPort=pipe?undefined:o.port;
  if(!pipe&&suppliedPort===undefined)
   throw Object.assign(TypeError('The "options" or "port" or "path" argument must be specified'),{code:'ERR_MISSING_ARGS'});
  const reservation=bound.reserved(this);
  if(reservation){
   if(localPort!==undefined||localAddress!==undefined)
    bound.invalidValue("Cannot specify localPort or localAddress with a bound socket");
   if(pipe!==this._pipe)bound.invalidValue("Bound socket type does not match destination");
  }
  const hostname=pipe?undefined:o.host;
  const host=hostname||'localhost';
  if(typeof host!=='string')throw optionType('host','of type string',host);
  if(host.includes('\0'))throw Object.assign(TypeError("The property 'options.host' must be a string without null bytes. Received "+require('util').inspect(host)),{code:'ERR_INVALID_ARG_VALUE'});
  if(!pipe&&localAddress&&!isIP(localAddress))throw Object.assign(TypeError('Invalid IP address: '+localAddress),{code:'ERR_INVALID_IP_ADDRESS'});
  if(!pipe&&localPort!=null){
   if(typeof localPort!=='number')throw optionType('localPort','of type number',localPort);
   portNumber(localPort);
  }
  if(!pipe&&typeof suppliedPort!=='number'&&typeof suppliedPort!=='string')
   throw optionType('port','of type number or string',suppliedPort);
  const port=pipe?undefined:portNumber(suppliedPort);
  const lookup=pipe||isIP(host)?undefined:o.lookup;
  if(lookup!=null&&typeof lookup!=='function')throw optionType('lookup','of type function',lookup);
  if(o.autoSelectFamily!=null&&typeof o.autoSelectFamily!=='boolean'){
   throw Object.assign(TypeError('autoSelectFamily must be of type boolean'),{code:'ERR_INVALID_ARG_TYPE'});
  }
  const nextAttemptTimeout=o.autoSelectFamilyAttemptTimeout==null?attemptTimeout:checkedAttemptTimeout(o.autoSelectFamilyAttemptTimeout);
  if(this.connecting||this._id!==null)throw error('socket already connected','ERR_SOCKET_ALREADY_BOUND');
  this._attemptTimeout=nextAttemptTimeout;
  if(this.destroyed){
   this._undestroy();
   if(this.write===writeAfterFIN)delete this.write;
   this._hadError=false;
   this._bytesRead=this._bytesWritten=this._inFlight=0;
   this._local=this._peer=this._destination=this._resolving=null;
   this._wantRead=false;
  }
  this._scope=context.snapshot();
  this._pipe=pipe;
  if(o.noDelay!==undefined)this._noDelay=!!o.noDelay;
  if(o.keepAlive!==undefined)this.setKeepAlive(!!o.keepAlive,o.keepAliveInitialDelay);
  const signal=o.signal===undefined?this.#signal:checkSignal(o.signal);
  const blockList=checkList(o.blockList??this.blockList);
  if(onConnect)this.once('connect',onConnect);
  const previousSignal=this.#signal;
  this.#signal=undefined;
  delete this.autoSelectFamilyAttemptedAddresses;
  const attempt=this.#attempt={onConnect};
  const current=()=>this.#attempt===attempt&&!this.destroyed;
  const fail=err=>{if(current())this.destroy(err)};
  this.connecting=true;
  // The published attempt now guards the socket. A lookup callback can
  // destroy this attempt and immediately reuse the same Socket.
  this.#connectSetup=false;
  let requestedFamily,all,hints;
  let previousTimer,previousTimeout,previousTimeoutMs,changingTimer=false;
  try{
   if(signal!==undefined){
    const abort=()=>{if(current())fail(abortError(signal))};
    if(signal.aborted){queueMicrotask(abort);return this}
    const watch=addAbortListener(signal,abort);
    attempt.unwatch=()=>watch[Symbol.dispose]();
    if(!current()){attempt.unwatch();return this}
   }
   const timeout=o.timeout;
   if(!current())return this;
   if(timeout){
    previousTimer=this._timeout;
    previousTimeout=this.timeout;
    previousTimeoutMs=this._timeoutMs;
    if(!current())return this;
    changingTimer=true;
    this._timeout=undefined;
    this.setTimeout(timeout);
   }
   if(current()&&!pipe&&!isIP(host)){
    const requested=o.family;
    if(!current())return this;
    requestedFamily=requested==='IPv4'?4:requested==='IPv6'?6:requested;
    all=!reservation&&(o.autoSelectFamily??selectFamily)&&!requestedFamily&&!localAddress;
    if(!current())return this;
    hints=o.hints||(!requestedFamily?ADDRCONFIG:0);
   }
  }catch(err){
   if(current()){
    if(changingTimer){
     changingTimer=false;
     // Option setters may themselves have caused the setup failure.
     try{
      if(this._timeout&&this._timeout!==previousTimer)timers.clearTimeout(this._timeout);
      this._timeout=previousTimer;
      this._timeoutMs=previousTimeoutMs;
      this.timeout=previousTimeout;
     }catch{/* Still unwind listeners and preserve the setup error. */}
    }
    this.#attempt=undefined;
    this.connecting=false;
    this.#signal=previousSignal;
    try{
     if(attempt.onConnect)this.removeListener('connect',attempt.onConnect);
    }catch{/* Keep the connect setup error. */}
    try{attempt.unwatch?.()}catch{/* Likewise for custom signals. */}
   }
   throw err;
  }finally{
   if(changingTimer&&previousTimer&&previousTimer!==this._timeout)timers.clearTimeout(previousTimer);
  }
  if(!current())return this;
  const dial=(...args)=>{
   if(!current())return;
   const id=b.rpc(...args);
   if(!current()){b.rpc('command',id,'close');return}
   this._id=id;
   if(reservation)bound.consumed(this);
   b.sockets.set(id,this);
   if(this._unref)this._option("ref",false);
   if(this._wantRead)this._read();
  };
  if(this._pipe){
   try{dial('unix_connect',path,name,ca,reservation?.id)}
   catch(e){queueMicrotask(()=>fail(e))}
   return this;
  }
  const open=(ip,family)=>{
   if(!current())return;
   const type=family===6?'IPv6':'IPv4';
   if(blockList?.check(ip,type))throw error('IP address blocked','ERR_IP_BLOCKED');
   if(!current())return;
   this.emit('connectionAttempt',ip,port,family);
   if(!current())return;
   attempt.address=ip;attempt.family=family;attempt.port=port;
   attempt.addresses?.push(ip+':'+port);
   this._destination={address:ip,port,family:type};
   if(reservation && reservation.address.family!==type)
    throw Object.assign(error('connect EINVAL','EINVAL'),{syscall:'connect',address:ip,port});
   // A nonzero source port must come from a host-approved reservation.
   // Both the source and the destination are checked by the native host.
   const source=localPort?new BoundSocket({host:localAddress||(family===6?'::':'0.0.0.0'),port:localPort}):null;
   try{
    const id=source?bound.reserved(source).id:reservation?.id;
    dial('connect',ip,port,name,name!==null,false,ca,source?undefined:localAddress,rejectUnauthorized===false,null,proxy,id,alpnProtocols,
      name!==null && !!this._trace,session,name!==null && !!this.encrypted,
      this._tlsVersion);
   }catch(err){
    if(source)bound.rollback(source);
    throw err;
   }
   if(source)bound.release(source);
  };
  const start=(ip,family)=>{
   try{open(ip,family)}
   catch(e){
    if(current())this.emit('connectionAttemptFailed',ip,port,family,e);
    throw e;
   }
  };
  const wait=pending=>{
   // A TLS application check can already own the write barrier. DNS
   // completion must never release it before the native handshake.
   this._resolving??=pending;
   pending.then(()=>{if(current()&&this._resolving===pending)this._resolving=null},fail);
  };
  const family=isIP(host);
  if(family){
   if(reservation){
    try{start(host,family)}catch(e){queueMicrotask(()=>fail(e))}
   }else{
    // Let the caller install attempt listeners. Hold any immediate writes
    // until the host accepts this specific connection generation.
    wait(Promise.resolve().then(()=>start(host,family)));
   }
  }else{
   // Resolving a name never grants TCP. Each address is rechecked by the host.
   const family=requestedFamily;
   // Install the wait before calling user lookup. It may synchronously
   // write, destroy and even start another connection on the same Socket.
   if(!current())return this;
   const {promise,resolve,reject}=Promise.withResolvers();
   wait(promise.then(value=>{
    if(!current())return;
    const rows=candidates(this,host,port,value,all,current);
    if(rows.length>1){
     this.autoSelectFamilyAttemptedAddresses=attempt.addresses=[];
     // Native TLS and proxy handshakes share the connect notification.
     // An application-level verification failure must never trigger fallback.
     if(name===null&&!proxy&&!this.encrypted)return connectCandidates(this,attempt,rows,start,current,this._attemptTimeout);
    }
    for(const [i,row] of rows.entries()){
     if(!current())return;
     try{start(row.address,row.family);return}catch(e){
      if(i===rows.length-1||!['EACCES','ERR_IP_BLOCKED'].includes(e.code))throw e;
     }
    }
   },e=>{
    if(current())this.emit('lookup',e,undefined,undefined,host);
    throw e;
   }));
   try{
    if(lookup==null){
     // Implicit loopback needs no DNS capability, but still uses the lookup turn.
     if(!hostname)resolve(family===6?{address:"::1",family:6}:{address:"127.0.0.1",family:4});
     else resolve(dns.lookup(host,{family,hints,all}));
    }else{
     lookup(host,{family:family||0,hints,all},(err,value,family)=>{
      if(err)reject(err);
      else if(current()){
       // The caller can reuse its result array after the lookup callback.
       // The single-address path must never inspect a second candidate.
       try{
        if(!Array.isArray(value)){resolve({address:value,family});return}
        const count=all?value.length:Math.min(1,value.length);
        const rows=[];
        for(let i=0;i<count&&current();i++){
         const row=value[i];
         rows.push({address:row?.address,family:row?.family});
        }
        resolve(rows);
       }catch(e){reject(e)}
      }
     });
    }
   }catch(err){reject(err)}
  }
  return this;
 }
 _adoptEndpoints(info){
  const endpoint=(address,port,family)=>address ? {address,port,family:family??('IPv'+isIP(address))} : null;
  this._local=endpoint(info.localAddress,info.localPort,info.localFamily);
  this._peer=endpoint(info.remoteAddress,info.remotePort,info.remoteFamily);
 }
 hostConnected(tls,local,authorized=!this.authorizationError){
  const id=this._id;
  if(this.#attempt){
   this.#attempt.onConnect=undefined;
   this.#attempt.finish?.();
  }
  if(local)this._local=local;
  if(this._destination)this._peer=this._destination;
  this.connecting=false;this._touch();
  this._applyOptions();
  if(tls){this.authorized=authorized;this._tlsInfo=tls;this.emit('secureConnect')}
  else this.emit('connect');
  if(this.destroyed||this._id!==id)return;
  this.emit('ready');
  if(this.destroyed||this._id!==id)return;
  if(this._wantRead)this._read();else if(!this.isPaused())this.read(0);
 }
 hostData(bytes){
  if(this[idle])return this.destroy();
  if(!this.#onread){
   this._bytesRead+=bytes.byteLength;
   this._touch();
   this.push(Buffer.from(bytes.buffer,bytes.byteOffset,bytes.byteLength));
   return;
  }
  if(this.destroyed||this._id===null)return;
  // A native read credit delivers one frame. Never overwrite a paused tail.
  if(this.#readFrame)return this.destroy(error('Unexpected overlapping read','ENOBUFS'));
  this.#readRequested=false;
  this._touch();
  this.#readFrame={bytes,offset:0};
  this.#deliverRead();
 }
 #deliverRead(){
  if(this.#readBusy||this.#readPaused||this.#readRequested||this.connecting||
     this.destroyed||this._id===null||this.readableEnded)return;
  const id=this._id,generation=this.#readGeneration;
  const current=()=>!this.destroyed&&this._id===id&&this.#readGeneration===generation;
  const state=this.#onread;
  const {generate,callback}=state;
  this.#readBusy=true;
  try{
   if(state.buffer===null){
    const first=generate();
    if(!current())return;
    if(!(first instanceof Uint8Array))return this.destroy(error('Invalid onread buffer','ERR_INVALID_ARG_TYPE'));
    state.buffer=first;
   }
   while(current()&&!this.#readPaused){
    const buffer=state.buffer;
    if(!buffer.byteLength)return this.destroy(error('Empty onread buffer','ERR_OUT_OF_RANGE'));
    const frame=this.#readFrame;
    if(!frame){
     this.#readRequested=b.rpc('command',id,'resume');
     if(!this.#readRequested)this.destroy(error('Socket read rejected','ENOBUFS'));
     return;
    }
    const n=Math.min(buffer.byteLength,frame.bytes.byteLength-frame.offset);
    if(!n){this.#readFrame=undefined;continue}
    Uint8Array.prototype.set.call(buffer,frame.bytes.subarray(frame.offset,frame.offset+n));
    frame.offset+=n;
    if(frame.offset===frame.bytes.byteLength)this.#readFrame=undefined;
    this._bytesRead+=n;
    const proceed=callback.call(this,n,buffer)!==false;
    if(!current())return;
    if(generate){
     const next=generate();
     if(!current())return;
     if(next instanceof Uint8Array)state.buffer=next;
    }
    // A pause listener can resume synchronously. The outer loop then
    // consumes the saved tail before asking the host for another frame.
    if(!proceed)this.pause();
   }
  }finally{
   if(this.#readGeneration===generation)this.#readBusy=false;
  }
 }
 pause(){
  if(this.#onread)this.#readPaused=true;
  return super.pause();
 }
 #restartRead(){
  this.#readPaused=false;
  this._wantRead=true;
  this.#deliverRead();
 }
 resume(){
  const result=super.resume();
  if(this.#onread){
   // Prime the stream before delivering a saved tail. The scheduled
   // resume turn must not read past a fresh pause from the callback.
   if(this.#readPaused)super.read(0);
   this.#restartRead();
  }
  return result;
 }
 read(n){
  if(this.#onread)this.#restartRead();
  return super.read(n);
 }
 hostWritten(cb){const f=this._writes.get(cb);if(f){this._writes.delete(cb);this._touch();f()}}
 hostClosed(reason){
  const attempt=this.#attempt;
  const failed=this.connecting&&attempt?.address;
  this._id=null;
  const failure=failed?connectFailure(reason,attempt.address,attempt.port):error(reason||'socket closed');
  if(failed){
   const {address,port,family}=attempt;
   const canceled=failure.code==='ECANCELED';
   this.emit('connectionAttemptFailed',address,port,family,failure);
   if(this.destroyed||this.#attempt!==attempt)return;
   if(attempt.next)return attempt.next(failure,canceled);
  }
  this.connecting=false;
  this.#drainWrites(failure);
  if(this.destroyed||this.#attempt!==attempt)return;
  if(reason)this.destroy(failure);else{this.push(null);this.destroy()}
 }
 #drainWrites(err){
  // A failed native write can reenter _destroy through Duplex.onwrite.
  const callbacks=this._writes;
  this._writes=new Map();
  for(const cb of callbacks.values())cb(err);
 }
 #awaitSocket(retry,cb){
  // Duplex serializes one _write or _final across DNS and TLS acceptance.
  // Finish it during teardown, before _undestroy can reuse the write state.
  const pending=this._resolving;
  this.#pendingWrite={pending,retry,cb};
  pending.then(()=>this.#resume(pending),err=>this.#resume(pending,err));
 }
 #resume(pending,err){
  const write=this.#pendingWrite;
  if(!write||write.pending!==pending)return;
  this.#pendingWrite=undefined;
  if(err)write.cb(err);else write.retry();
 }
 _read(){
  this._wantRead=true;
  if(this.#onread){if(!this.connecting)this.#deliverRead();return}
  if(this._id!==null)b.rpc('command',this._id,'resume');
 }
 _write(chunk,enc,cb){
  if(this._resolving)return this.#awaitSocket(()=>this._write(chunk,enc,cb),cb);
  if(this._id===null){cb(error('socket not connected'));return}
  // Keep only one bounded native payload in flight. Writable retains the
  // original chunk until all slices finish, and calls the user callback once.
  let offset=0;
  const advance=context.bind(err=>{
   if(err||offset===chunk.length){
    this._inFlight=0;
    cb(err);
    return;
   }
   const id=b.nextId();
   // A TLS socket may cap the plaintext handed to the native provider. The
   // bound is private per-instance state, never derived from peer data.
   const bound=fragment.getMaxSendFragment(this);
   const limit=this.encrypted&&bound>0?bound:1024*1024;
   const part=chunk.subarray(offset,offset+limit);
   this._writes.set(id,advance);
   if(!b.write(this._id,id,part)){
    this._writes.delete(id);
    this._inFlight=0;
    cb(error('EACCES: write rejected or queue full'));
    return;
   }
   offset+=part.length;
   this._inFlight=offset;
   this._bytesWritten+=part.length;
  });
  advance();
 }
 _final(cb){
  if(this._resolving)return this.#awaitSocket(()=>this._final(cb),cb);
  // A TLS peer may have already sent EOF. Wait for close_notify to flush
  // before Writable can auto-destroy and cancel the native socket.
  if(this.encrypted && this._id!==null){
   const id=b.nextId();
   this._writes.set(id,context.bind(cb));
   if(b.rpc('command',this._id,'end',String(id)))return;
   this._writes.delete(id);
   cb(error('TLS shutdown rejected'));
   return;
  }
  if(this._id!==null)b.rpc('command',this._id,'end');
  cb();
 }
 _cleanup(err,cb){
  this.#readGeneration++;
  this.#readFrame=undefined;
  this.#readRequested=false;
  this.#readBusy=false;
  this.#readPaused=false;
  if(this.#onread?.generate)this.#onread.buffer=null;
  const attempt=this.#attempt;
  const waiting=this.#pendingWrite;
  this.#pendingWrite=this.#attempt=undefined;
  this._resolving=null;
  bound.release(this);
  this._hadError=!!err;
  this.connecting=false;
  if(this._id!==null){
   const id=this._id,claim=accepting.get(this);
   this._id=null;b.sockets.delete(id);b.rpc('command',id,'close');
   if(claim&&claim.id===id)claim.closed=true;
  }
  if(this._timeout)timers.clearTimeout(this._timeout);
  attempt?.unwatch?.();
  attempt?.finish?.();
  if(attempt?.onConnect)this.removeListener('connect',attempt.onConnect);
  this.#drainWrites(err||error('socket destroyed'));
  if(waiting)waiting.cb(err||error('Socket closed before the connection was established','ERR_SOCKET_CLOSED_BEFORE_CONNECTION'));
  cb(err);
 }
 _destroy(err,cb){
  // A TLS peer that already sent EOF may be waiting for our close_notify. When
  // the application explicitly destroys the socket after secureConnection on
  // the server side, flush the alert through _final and wait for the native
  // ACK before cancelling the host socket. Any error, pending write, or
  // already-closed state keeps the ordinary immediate teardown path.
  if(this.encrypted && !err && !this._resolving && (this.readableEnded || (this._tlsInfo && this.server)) &&
     this._id!==null && accepting.get(this)?.id!==this._id &&
     !this.writableEnded && this._writes.size===0 && !this._closingTls){
   this._closingTls=true;
   this._final(finalErr=>{
    this._closingTls=false;
    this._cleanup(finalErr||err,cb);
   });
   return;
  }
  this._cleanup(err,cb);
 }
 _touch(){if(this._timeoutMs){if(this._timeout)timers.clearTimeout(this._timeout);this._timeout=timers.setTimeout(()=>this.emit('timeout'),this._timeoutMs).unref()}}
 setTimeout(ms,cb){if(cb)this.once('timeout',cb);if(this._timeout)timers.clearTimeout(this._timeout);this.timeout=this._timeoutMs=ms;this._touch();return this}
 _option(key,value){
  if(this._id!==null)return b.rpc('socket_option',this._id,key,value);
 }
 _applyOptions(){
  if(this._pipe)return;
  if(this._tos!==undefined)this._option('tos',this._tos);
  if(this._noDelay!==undefined)this._option('nodelay',this._noDelay);
  if(this._keepAlive?.[0])this._option('keepalive',this._keepAlive);
 }
 setNoDelay(enabled=true){
  this._noDelay=!!enabled;
  if(!this.connecting&&!this._pipe)this._option('nodelay',this._noDelay);
  return this;
 }
 setKeepAlive(enabled=false,initialDelay=0,interval,count){
  if(enabled!==null&&typeof enabled==='object'){
   const options=enabled;
   enabled=options.enable;
   initialDelay=options.initialDelay;
   interval=options.interval;
   count=options.count;
  }
  const value=[!!enabled,~~(initialDelay/1000)*1000];
  if(interval!==undefined||count!==undefined){
   value.push(interval===undefined?null:~~(interval/1000)*1000);
   if(count!==undefined)value.push(count);
  }
  if(this._id===null||this.connecting){
   this._keepAlive=value;
  }else if(!this._pipe){
   const prev=this._keepAlive;
   if(value[0]!==!!prev?.[0] || value[0]&&
      (prev[1]!==value[1]||prev[2]!==value[2]||prev[3]!==value[3])){
    this._keepAlive=value;
    this._option('keepalive',value);
   }
  }
  return this;
 }
 setTypeOfService(tos){
  if(typeof tos!=='number'||Number.isNaN(tos)){
   throw Object.assign(TypeError('The "tos" argument must be of type number. Received '+require('./argument-errors.ts').received(tos)),{code:'ERR_INVALID_ARG_TYPE'});
  }
  if(!Number.isInteger(tos)||tos<0||tos>255){
   const expected=Number.isInteger(tos)?'>= 0 && <= 255':'an integer';
   throw Object.assign(RangeError('The value of "tos" is out of range. It must be '+expected+'. Received '+tos),{code:'ERR_OUT_OF_RANGE'});
  }
  if(this._id===null||this.connecting||this._pipe){
   this._tos=tos;
   return this;
  }
  if(tos!==this._tos){
   this._tos=tos;
   this._option('tos',tos);
  }
  return this;
 }
 getTypeOfService(){
  const current=!this.connecting&&!this._pipe?this._option('tos',null):null;
  return current??this._tos??0;
 }
 resetAndDestroy(){
  if(this._pipe)throw Object.assign(TypeError('This handle type cannot be sent'),{code:'ERR_INVALID_HANDLE_TYPE'});
  if(this.destroyed)return this;
  if(this.connecting){
   const reset=()=>this.resetAndDestroy();
   this.once('connect',reset);
   this.once('close',()=>this.removeListener('connect',reset));
   return this;
  }
  if(this._id===null)return this.destroy(error('Socket is closed','ERR_SOCKET_CLOSED'));
  this._option('reset',true);
  return this.destroy();
 }
 ref(){this._unref=false;this._option('ref',true);return this}
 unref(){this._unref=true;this._option('ref',false);return this}
 destroySoon(){
  if(this.writable&&!this.writableEnded)this.end();
  if(this.writableFinished)this.destroy();
  else if(!this.destroyed){
   const finish=()=>this.destroy();
   this.once('finish',finish);
   this.once('close',()=>this.removeListener('finish',finish));
  }
 }
 address(){return this.localAddress ? {...this._local} : {}}
 get pending(){return this.connecting||(this._id===null&&!this._tlsTransport)}
 get readyState(){
  if(this.connecting)return 'opening';
  if(this.readable)return this.writable?'open':'readOnly';
  return this.writable?'writeOnly':'closed';
 }
 // Writable counts the current write until its callback. That chunk is
 // already included in the number of bytes accepted by the native queue.
 get bufferSize(){return this._id===null&&!this._tlsTransport&&!this.connecting?undefined:Math.max(0,this.writableLength-this._inFlight)}
 get bytesWritten(){return this._bytesWritten===undefined?undefined:this._bytesWritten+(this.bufferSize??0)}
 get bytesRead(){return this._bytesRead}
 get localAddress(){return this._id===null&&!this._tlsTransport&&!bound.reserved(this)?undefined:this._local?.address}
 get localPort(){return this._id===null&&!this._tlsTransport&&!bound.reserved(this)?undefined:this._local?.port}
 get localFamily(){return this._id===null&&!this._tlsTransport&&!bound.reserved(this)?undefined:this._local?.family}
 get remoteAddress(){return this._peer?.address}
 get remotePort(){return this._peer?.port}
 get remoteFamily(){return this._peer?.family}
}
for(const key of ['readyState','bufferSize','bytesWritten','bytesRead','localAddress','localPort','localFamily','remoteAddress','remotePort','remoteFamily']){
 Object.defineProperty(Socket.prototype,key,{configurable:false,enumerable:key!=='readyState'&&key!=='bufferSize'});
}
class Server extends EventEmitter{
 #unwatch;
 #generation={connections:0,closing:false,closed:true,scheduled:false};
 #emitting;
 get listening(){return this._listening}
 constructor(options,listener){
  super();
  if(typeof options==='function'){listener=options;options={}}
  this.options=options||{};
  if(this.options.blockList!=null)this.blockList=checkList(this.options.blockList);
  this._id=null;
  this._address=null;
  this._connections=new Set();
  this._listening=false;
  if(listener)this.on('connection',listener);
 }
 #starting=false;
 listen(port=0,host,backlog,callback){
  if(this.#starting||this._id!==null)throw error('server already listening','ERR_SERVER_ALREADY_LISTEN');
  this.#starting=true;
  try{
   return this.#listen(port,host,backlog,callback);
  }finally{
   this.#starting=false;
  }
 }
 #listen(port,host,backlog,callback){
  if(typeof backlog==='function')callback=backlog;
  if(typeof host==='function'){callback=host;host=undefined}
  if(typeof port==='function'){callback=port;port=0}
  if(netServerListen.hasSubscribers){ netServerListen.asyncStart.publish({server:this,options:typeof port==="object"?port:{port,host,backlog}}); }
  // A supplied reservation owns the endpoint. Do not read signal, host,
  // port or path from its wrapper, or treat a descriptor as a reservation.
  let handle;
  if(port instanceof BoundSocket)handle=port;
  else if(port!==null&&typeof port==='object'){
   handle=port.handle;
   if(handle!=null&&!(handle instanceof BoundSocket))throw optionType('handle','an instance of net.BoundSocket',handle);
   if(handle==null&&(port.fd!==undefined||port._handle!==undefined)){
    throw error('Listening on an external handle is unavailable','ENOTSUP');
   }
  }
  const signal=handle==null?checkSignal(port?.signal):undefined;
  const binding=handle==null?undefined:bound.transfer(handle,this);
  if(binding)port=typeof binding.address==='string'?{__proto__:null,path:binding.address}:{__proto__:null,host:binding.address.address,port:binding.address.port};
  const path=typeof port==='object'?port.path:typeof port==='string'&&!/^\d+$/.test(port)?port:undefined;
  // Only shared TCP listeners participate in the cluster notification.
  const channel=!binding&&path===undefined&&b.clusterEvents.get(0);
  const shared=channel&&process.connected&&
   (typeof port!=='object'||(port.reusePort!==true&&!port.exclusive));
  if(typeof port==='object'){host=port.host;port=port.port}
  if(host==='localhost')host='127.0.0.1';
  let endpoint;
  try{
   endpoint=path!==undefined?b.rpc('unix_listen',path,true,!!this._tls,0,0,binding?.id)
    :b.rpc('server_listen',host||'127.0.0.1',portNumber(port),!!this._tls,true,false,0,0,0,binding?.id,this._tls?this._alpnProtocols:null,!!this._alpnCallback,!!this._trace,
      this._tls&&typeof this.getTicketKeys==='function'?this.getTicketKeys().toString('base64'):undefined,this._tlsVersion);
   if(binding)bound.consumed(this);
  }catch(e){
   if(binding)bound.rollback(this);
   if(e?.code!=='EADDRINUSE'){
    if(netServerListen.hasSubscribers)netServerListen.error.publish({server:this,error:e});
    throw e;
   }
   const address=path??host??'127.0.0.1';
   const where=path??(address+':'+port);
   Object.assign(e,{syscall:'listen',address,errno:-98,
    message:'listen EADDRINUSE: address already in use '+where});
   if(path===undefined)e.port=Number(port);
   try{
    if(netServerListen.hasSubscribers)netServerListen.error.publish({server:this,error:e});
   }finally{
    process.nextTick(()=>this.emit('error',e));
   }
   return this;
  }
  this.#generation={connections:0,closing:false,closed:false,scheduled:false};
  this._id=endpoint.id;
  if(this._unref)this.unref();
  this._address=binding?.address??endpoint.path??{address:endpoint.address,family:endpoint.family,port:endpoint.port};
  this._scope=context.snapshot();
  this._listening=true;
  b.servers.set(this._id,this);
  const generation=this.#generation;
  const current=()=>this.#generation===generation&&this._id===endpoint.id&&
   this.listening&&!generation.closing&&b.servers.get(endpoint.id)===this;
  let listener,notify;
  const cleanup=()=>{
   const pending=listener,clusterListener=notify;
   listener=notify=undefined;
   try{if(clusterListener)this.removeListener('listening',clusterListener)}
   finally{if(pending)this.removeListener('listening',pending)}
  };
  try{
   if(signal!==undefined){
    const onAbort=()=>{
     if(this.#generation===generation&&this._id===endpoint.id&&this.listening)this.close();
    };
    if(signal.aborted)process.nextTick(onAbort);
    else{
     this.#unwatch=watchAbort(signal,onAbort);
     if(signal.aborted)process.nextTick(onAbort);
    }
   }
   if(callback){
    if(typeof callback!=='function')throw Object.assign(TypeError('The "listener" argument must be of type function'),{code:'ERR_INVALID_ARG_TYPE'});
    listener=(...args)=>{
     if(!listener||this.#generation!==generation)return;
     const pending=listener;
     listener=undefined;
     this.removeListener('listening',pending);
     return Reflect.apply(callback,this,args);
    };
    listener.listener=callback;
    this.on('listening',listener);
   }
   // The listen callback can close this endpoint before the cluster
   // announcement. Listeners registered after listen() run after it.
   if(shared&&current()){
    notify=()=>{
     if(!notify)return;
     notify=undefined;
     if(b.clusterEvents.get(0)===channel&&process.connected&&current())
      require('./cluster-channel.ts').notifyListening(endpoint);
    };
    this.once('listening',notify);
   }
   if(netServerListen.hasSubscribers)netServerListen.asyncEnd.publish({server:this});
   queueMicrotask(()=>{
    try{if(current())this.emit('listening')}
    catch(err){
     try{cleanup()}catch{/* Preserve the original listener failure. */}
     throw err;
    }
    cleanup();
   });
  }catch(err){
   if(this.#generation===generation&&this._id===endpoint.id){
    try{this.close()}catch{}
    const unwatch=this.#unwatch;
    this.#unwatch=undefined;
    try{unwatch?.()}catch{}
   }
   try{cleanup()}catch{/* Preserve the registration failure. */}
   throw err;
  }
  return this;
 }
 _socket(){return new Socket(this.options)}
 _accept(id,info){
  const generation=this.#generation;
  let tls,scope,connections,socket,handoff;
  const claim={id,closed:false};
  let installing=false,counted=false,committed=false,failed=false;
  const release=()=>{
   if(!counted)return;
   counted=false;
   generation.connections--;
   try{connections.delete(socket)}finally{this._finishClose(generation)}
  };
  try{
   // Both TLS tokens must still identify the original objects after any
   // application code run by admission, option setters or newListener.
   if(Object.hasOwn(info,'helloToken')||Object.hasOwn(info,'rawToken'))handoff=this._acceptTLS(info);
   tls=!!this._tls;
   scope=this._scope;
   connections=this._connections;
   const listener=info.server;
   const current=()=>(!handoff||handoff.valid())&&(tls||this.listening)&&
    this._id===listener&&b.servers.get(listener)===this&&this._connections===connections&&
    this.#generation===generation&&!generation.closed;
   // An accepted TLS handshake may finish after close(), until the host
   // actually retires that listener. Never adopt into a later generation.
   if(!current())return;
   const max=this.maxConnections;
   if(max!=null&&connections.size>=max){
    if(typeof this._address==='string')this.emit('drop');
    else this.emit('drop',{
     __proto__:null,
     localAddress:info.localAddress,localPort:info.localPort,localFamily:info.localFamily,
     remoteAddress:info.remoteAddress,remotePort:info.remotePort,remoteFamily:info.remoteFamily
    });
    return;
   }
   const list=this.blockList;
   if(list&&(!info.remoteAddress||!info.remoteFamily||list.check(info.remoteAddress,info.remoteFamily)))return;
   if(!current()||b.sockets.has(id))return;
   socket=handoff?.socket??this._socket();
   const ready=expected=>socket&&!socket.destroyed&&!socket.connecting&&
    socket._id===expected&&(handoff?.promise?socket._resolving===handoff.promise:!socket._resolving)&&current();
   if(!socket||accepting.has(socket)||connections.has(socket)||!ready(null))return;
   accepting.set(socket,claim);
   installing=true;
   socket._adoptEndpoints(info);
   socket.server=this;
   socket._scope=scope;
   socket._pipe=typeof this._address==="string";
   if(!ready(null)||b.sockets.has(id))return;
   socket._id=id;
   if(socket._id!==id||claim.closed||b.sockets.has(id))return;
   b.sockets.set(id,socket);
   socket._applyOptions();
   if(tls){
    socket._tlsInfo=info;socket.servername=info.servername??false;
    const negotiated=info.alpnProtocol;
    socket.alpnProtocol=typeof negotiated==="string"&&negotiated!==""?negotiated:false;
   }
   if(this.options.pauseOnConnect)socket.pause();
   if(!ready(id)||b.sockets.get(id)!==socket)return;
   generation.connections++;
   counted=true;
   connections.add(socket);
   socket.once('close',release);
   if(!counted||claim.closed)return;
   handoff?.attach(socket,id);
   if(!connections.has(socket)||!ready(id)||!counted||claim.closed||b.sockets.get(id)!==socket)return;
   if(handoff&&!handoff.commit())return;
   committed=true;
  }catch(err){
   failed=true;
   throw err;
  }finally{
   if(committed)accepting.delete(socket);
   else{
    // Keep unwinding if a cleanup hook throws. Preserve the first failure.
    let cleanup;
    const clean=fn=>{try{fn()}catch(err){cleanup??={err}}};
    const owner=b.sockets.get(id);
    const transferred=owner!==undefined&&owner!==socket;
    if(installing){
     if(owner===socket)b.sockets.delete(id);
     clean(()=>{if(socket._id===id)socket._id=null});
     accepting.delete(socket);
    }
    if(!transferred&&!claim.closed)clean(()=>b.rpc('command',id,'close'));
    clean(release);
    if(installing)clean(()=>socket.removeListener('close',release));
    if(handoff)clean(()=>handoff.rollback(clean));
    if(socket&&!transferred&&!handoff?.socket)clean(()=>{
     if(!accepting.has(socket)&&!connections.has(socket)&&socket._id===null&&
        !socket.connecting&&!socket._resolving&&!socket.destroyed)socket.destroy();
    });
    if(!failed&&cleanup)throw cleanup.err;
   }
  }
  // Listener exceptions belong to the application. The connection is now
  // installed, and its normal close listener owns the generation count.
  context.scope(scope,()=>{
   if(!this.emit(tls?'secureConnection':'connection',socket))socket.destroy();
   if(netServerSocketChannel.hasSubscribers){ netServerSocketChannel.publish({socket}); }
   // Start a bounded read for a FIN even if the peer never sends data.
   if(!socket.destroyed&&!socket.isPaused())socket.read(0);
  },undefined,[]);
 }
 ref(){this._unref=false;if(this._id!==null)b.rpc('server_ref',this._id,true);return this}
 unref(){this._unref=true;if(this._id!==null)b.rpc('server_ref',this._id,false);return this}
 getConnections(callback){
  process.nextTick(callback,null,this._connections.size);
  return this;
 }
 address(){
  const address=this._address;
  if(address===null||typeof address==='string')return address;
  // The host can still be draining this listener's TLS handshakes.
  return this.#generation.closing?null:{...address};
 }
 close(cb){
  const generation=this.#generation;
  const running=this._id!==null&&!generation.closing;
  if(running){
   b.rpc('server_close',this._id);
   this._listening=false;
  }
  generation.closing=true;
  // A listener can be bound again while sockets from this run drain.
  if(typeof cb==='function'){
   const onClose=()=>{
    if(this.#emitting!==generation)return;
    this.removeListener('close',onClose);
    if(running)cb.call(this);
    else cb(error('server is not running','ERR_SERVER_NOT_RUNNING'));
   };
   if(running)onClose.listener=cb;
   this.on('close',onClose);
  }
  this._finishClose(generation);
  return this;
 }
 async [Symbol.asyncDispose](){
  if(this._id===null||this.#generation.closing)return;
  await Reflect.apply(promisify(this.close),this,[]);
 }
 _closed(){
  const generation=this.#generation;
  const unwatch=this.#unwatch;
  this.#unwatch=undefined;
  this._listening=false;
  if(typeof this._address!=='string')this._address=null;
  this._id=null;
  generation.closing=true;
  generation.closed=true;
  try{unwatch?.()}catch{/* The listener has already closed in the host. */}
  this._finishClose(generation);
 }
 _finishClose(generation=this.#generation){
  if(!generation.closing||!generation.closed||generation.connections||generation.scheduled)return;
  generation.scheduled=true;
  process.nextTick(()=>{
   if(this.#generation===generation){
    this.#generation={connections:0,closing:false,closed:true,scheduled:false};
   }
   const previous=this.#emitting;
   this.#emitting=generation;
   try{this.emit('close')}finally{this.#emitting=previous}
  });
 }
}
Object.defineProperty(Server.prototype,"listening",{enumerable:true});
function createConnection(...args){
 const socket=new Socket(typeof args[0]==='object'&&args[0]||{});
 try{return socket.connect(...args)}
 catch(err){
  // A failed factory call leaves no socket for the caller to retry or close.
  bound.rollback(socket);
  throw err;
 }
}
// Node also accepts net.Server(listener) and net.Socket() without new.
function callable(ctor,name){
 Object.defineProperty(ctor,'name',{value:name});
 const wrapper=new Proxy(ctor,{apply(target,receiver,args){return Reflect.construct(target,args)}});
 Object.defineProperty(ctor.prototype,'constructor',{value:wrapper});
 return wrapper;
}
const TcpSocket=callable(Socket,'Socket'), TcpServer=callable(Server,'Server');
module.exports={
 BlockList,SocketAddress,BoundSocket,
 connect:createConnection,createConnection,createServer:(...args)=>new Server(...args),
 isIP,isIPv4,isIPv6,Server:TcpServer,Socket:TcpSocket,Stream:TcpSocket,
 getDefaultAutoSelectFamily:()=>selectFamily,setDefaultAutoSelectFamily,
 getDefaultAutoSelectFamilyAttemptTimeout:()=>attemptTimeout,setDefaultAutoSelectFamilyAttemptTimeout,
};

// Host-backed platform feature probe for the official common/net helper.
Object.defineProperty(module.exports,Symbol.for("cavetto.net.canBindLoopback"),{
 value:address=>b.rpc("can_bind_loopback",address)
});
