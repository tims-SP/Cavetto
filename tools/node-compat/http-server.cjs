// Node API semantics only. The trusted native provider owns listening,
// HTTP framing, connection lifecycle, quotas, and revocation.
const {EventEmitter}=require('events'),{Buffer}=require('buffer'),b=require('./bridge.cjs');
const {promisify}=require('util');
const bound=require('./net-bound.ts');
const dc=require('./diagnostics.ts');
const onRequestStartChannel=dc.channel('http.server.request.start');
const onResponseCreatedChannel=dc.channel('http.server.response.created');
const onResponseFinishChannel=dc.channel('http.server.response.finish');
function traceRequest(server,request,response){
 const socket=request.socket;
 if(onResponseCreatedChannel.hasSubscribers)onResponseCreatedChannel.publish({request,response});
 if(onRequestStartChannel.hasSubscribers)onRequestStartChannel.publish({request,response,socket,server});
 response.once('finish',()=>{
  if(onResponseFinishChannel.hasSubscribers)onResponseFinishChannel.publish({request,response,socket,server});
 });
}
const fail=(code,message)=>Object.assign(Error(message),{code});
const {markPairs}=require('./http2-headers.ts');
const {validationFlags}=require('./http-validation.ts');
const checkingInterval=Symbol.for('cavetto.http.connectionsCheckingInterval');
const {addAbortListener}=require('./event-abort-listener.ts');
module.exports=function install(http){
 const {IncomingMessage,OutgoingMessage,STATUS_CODES}=http;
 // Hyper owns the connection. Keep its HTTP request ID separate from the
 // TCP resource table, including for sockets exposed by the connection event.
 class RequestSocket extends (require('./net.cjs').Socket){
  constructor(id,m){
   super();
   this.id=id;
   this._adoptEndpoints(m);
   this.encrypted=m.encrypted;
   if(m.encrypted)this.servername=m.servername??false;
  }
  get pending(){return false}
  get localAddress(){return this._local?.address}
  get localFamily(){return this._local?.family}
  get localPort(){return this._local?.port}
  _connect(){throw fail('EISCONN','Socket is already connected')}
  _read(){ /* HTTP framing owns this socket's input. */ }
  get writableHighWaterMark(){return this._httpMessage?.writableHighWaterMark??65536}
  get writableCorked(){return this._httpMessage?.writableCorked??0}
  cork(){this._httpMessage?.cork()}
  uncork(){this._httpMessage?.uncork()}
  // JS exposes the individual HTTP/1 chunk writes to socket wrappers.
  // Consume framing here, passing only complete payloads to Hyper, which
  // validates the response head and owns the wire transfer encoding.
  write(value,encoding,callback){
   if(typeof encoding==='function'){callback=encoding;encoding=undefined}
   if(!this.writable||this.destroyed)throw fail('ERR_SOCKET_CLOSED','Socket closed');
   const res=this._httpMessage;
   if(!res?._chunked)throw fail('ENOTSUP','Raw HTTP response writes require chunked encoding');
   const invalid=()=>fail('ERR_HTTP_INVALID_CHUNK','Invalid HTTP chunk framing');
   if(this._remaining===undefined){
    let line=typeof value==='string'?value:Buffer.from(value).toString('latin1');
    if(res._wireHead){
     if(!line.startsWith(res._wireHead))throw invalid();
     line=line.slice(res._wireHead.length);res._wireHead='';
    }
    if(line==='0\r\n\r\n'){
     // For an empty chunked response, close the body channel before
     // publishing the deferred head. Hyper can then write both the head
     // and the final chunk in one poll, as for a corked Node response.
     b.rpc('http_end',this.id,res._trailers);
     res.flushHeaders();
     // The terminating chunk belongs to this response, not the connection.
     if(this._connection===undefined)this.writable=false;
    }else if(line===''){
     res.flushHeaders();
    }else{
     if(!/^[0-9a-fA-F]{1,8}$/.test(line))throw invalid();
     this._remaining=parseInt(line,16);
     if(!this._remaining||this._remaining>1024*1024)throw invalid();
     this._delimiter=true;
    }
   }else if(this._delimiter){
    if(String(value)!=='\r\n')throw invalid();
    this._delimiter=false;
   }else if(this._remaining){
    const data=typeof value==='string'?Buffer.from(value,encoding||'utf8'):value;
    if(data.byteLength!==this._remaining)throw invalid();
    this._chunk=data;this._remaining=0;
   }else{
    if(String(value)!=='\r\n')throw invalid();
    const body=this._chunk;
    this._remaining=this._chunk=undefined;
    const overhead=body.byteLength.toString(16).length+4;
    res._framingBytes=(res._framingBytes||0)+overhead;
    res._sendBody(body,e=>{res._framingBytes-=overhead;callback?.(e)});
    return !res.writableNeedDrain;
   }
   if(callback)process.nextTick(callback);
   return true;
  }
  resume(){return this}
  end(data,encoding,callback){
   if(typeof data==='function'){callback=data;data=undefined}
   if(typeof encoding==='function'){callback=encoding;encoding=undefined}
   if(data!=null)this.write(data,encoding);
   if(this._connection!==undefined&&!this.destroyed){
    if(this.server&&!this.server._http2){
     this.#httpEnded=true;
     this.setTimeout(0);
    }
    if(this.id===null)this._endedBeforeRequest=true;
    b.rpc('http_end_connection',this._connection);
   }
   if(!this._httpMessage||this._httpMessage.finished)this.writable=false;
   if(callback)process.nextTick(callback);
   return this;
  }
  destroy(e){
   if(this.destroyed)return this;
   this.destroyed=true;
   this.writable=this.readable=false;
   // A response can leave the native request table before JS dispatches
   // its final write callback. The connection still owns the transport.
   const aborted=this.id!==null&&b.rpc('http_abort',this.id);
   if(!aborted&&this._connection!==undefined)b.rpc('http_destroy_connection',this._connection);
   if(e&&this.listenerCount('error'))this.emit('error',e);
   this.emit('close',!!e);
   return this;
  }
  #httpEnded=false;
  _touch(){
   const server=this.server;
   const key=this._connection;
   if(!server||server._http2||key===undefined)return super._touch();
   const ms=this._timeoutMs;
   if(!ms||this.destroyed||this.#httpEnded)return;
   // Overflowing public delay values use the ordinary timer's 1 ms clamp.
   if(ms>0x7fffffff)return super._touch();
   const timers=require('./timers.cjs');
   if(this._timeout)timers.clearTimeout(this._timeout);
   const serverId=server._id;
   const arm=delay=>{
    const timer=timers.setTimeout(()=>{
     if(this._timeout!==timer||this._timeoutMs!==ms||this.destroyed||this.#httpEnded||
       this.server!==server||this._connection!==key||server._id!==serverId)return;
     this._timeout=null;
     const idle=b.rpc('http_inactivity',key,serverId);
     if(idle===null)return;
     if(idle<ms)return arm(Math.max(1,ms-idle));
     this.emit('timeout');
    },delay).unref();
    this._timeout=timer;
   };
   arm(ms);
  }
  setTimeout(ms,callback){
   if(!Number.isSafeInteger(ms)||ms<0)throw fail('ERR_OUT_OF_RANGE','Invalid socket timeout');
   if(this.server)return super.setTimeout(ms,callback);
   this.timeout=ms;this._activeAt=performance.now();
   if(callback)this.once('timeout',callback);
   return this;
  }
 }
 class UpgradeSocket extends (require('./net.cjs').Socket){
  constructor(id,m){super({allowHalfOpen:false});this._id=id;this._upgraded=false;this._adoptEndpoints(m);this.encrypted=m.encrypted}
  _read(){if(this._upgraded)super._read();else this._wantRead=true}
  _sendBody(chunk,cb){
   const token=b.nextId();
   this._pending.set(token,require('./async-context.cjs').bind(cb));
   try{
    if(!b.write(this._id,token,chunk))throw fail('EACCES','response closed, revoked or over budget');
    this.flushHeaders();
   }catch(e){this._pending.delete(token);throw e}
  }
  _write(chunk,enc,cb){if(this._upgraded){super._write(chunk,enc,cb);return}
   if(this._rejected)return cb(fail('ERR_SOCKET_CLOSED','Socket closed'));
   try{
    if(chunk.length>16384)throw fail('EINVAL','unsupported upgrade handshake framing');
    const raw=Buffer.from(chunk).toString('latin1'),end=raw.indexOf('\r\n\r\n');
    if(end<0)throw fail('EINVAL','unsupported upgrade handshake framing');
    const lines=raw.slice(0,end).split('\r\n');const status=Number(/^HTTP\/1\.1 (\d{3})(?: |$)/.exec(lines.shift())?.[1]);
    const headers=lines.map(line=>{const i=line.indexOf(':');if(i<=0)throw fail('EINVAL','invalid upgrade header');return [line.slice(0,i),line.slice(i+1).trim()]});
    if(status===101){
     b.rpc('http_head',this._id,101,headers);
     this._upgraded=true;
     if(this._wantRead)super._read();
     // The host has adopted the upgrade. Use the normal socket write and
     // its acknowledgement for any binary bytes after the HTTP headers.
     if(end+4<raw.length)return super._write(chunk.subarray(end+4),enc,cb);
     cb();
    }
    else if(status>=400&&status<=599){b.rpc('http_head',this._id,status,headers,raw.slice(end+4));this._rejected=true;cb()}
    else throw fail('EINVAL','unsupported upgrade response')
   }catch(e){if(!this._upgraded)b.rpc('http_abort',this._id);cb(e)}
  }
  _httpDone(){
   if(this._upgraded||this.destroyed)return;
   // A refused, expired or abandoned request has no native socket to close.
   if(b.sockets.get(this._id)===this)b.sockets.delete(this._id);
   this._id=null;
   this.destroy();
  }
  _final(cb){if(this._rejected&&!this._upgraded)return cb();super._final(cb)}
  _destroy(e,cb){
   if(!this._upgraded&&this._id!==null){
    if(this._rejected){
     if(b.sockets.get(this._id)===this)b.sockets.delete(this._id);
     this._id=null;
    }else b.rpc('http_abort',this._id);
   }
   super._destroy(e,cb);
  }
 }
 function dispatchRequest(server,req,res,nativeContinue){
  if(req.httpVersion==='1.1'){
   let expect;
   for(let i=0;i<req.rawHeaders.length;i+=2){
    if(req.rawHeaders[i].toLowerCase()!=='expect')continue;
    const last=req.rawHeaders[i+1];
    expect=expect===undefined?last:expect+', '+last;
   }
   if(expect!==undefined){
    if(/(?:^|\W)100-continue(?:$|\W)/i.test(expect)){
     res._expect_continue=true;
     res._nativeContinue=nativeContinue;
     if(server.listenerCount('checkContinue')){server.emit('checkContinue',req,res);return}
     res.writeContinue();
    }else{
     if(server.listenerCount('checkExpectation'))server.emit('checkExpectation',req,res);
     else{res.writeHead(417,{Connection:'close'});res.end()}
     return;
    }
   }
  }
  if(!server.emit('request',req,res)){res.statusCode=404;res.end()}
 }
 const responseServers=new WeakMap();
 const responseConnections=new WeakMap();
 const connectionWatch=new WeakMap();
 const removedConnections=new WeakSet();
 class ServerResponse extends OutgoingMessage{
  removeHeader(name){
   const result=super.removeHeader(name);
   if(typeof name==='string'&&name.toLowerCase()==='connection')removedConnections.add(this);
   return result;
  }
  constructor(req){super(true);
   this._expect_continue=false;this._sent100=false;
   this.req=req;this.socket=req.socket;this.statusCode=200;this.statusMessage=undefined;this.sendDate=true;this.finished=false;this._pending=new Map();this._id=req.socket instanceof RequestSocket?req.socket.id:undefined;this._nativeClosed=false;if(this._id!==undefined)this.socket._httpMessage=this}
  get writableLength(){return super.writableLength+(this._framingBytes||0)}
  assignSocket(socket){
   if(this.socket||socket._httpMessage)throw fail('ERR_HTTP_SOCKET_ASSIGNED','Socket already assigned');
   socket._httpMessage=this;this.socket=socket;this.emit('socket',socket);
  }
  detachSocket(socket){
   if(socket._httpMessage!==this)throw fail('ERR_HTTP_SOCKET_ASSIGNED','Socket is not assigned to this response');
   socket._httpMessage=null;
   this.socket=null;
  }
  writeInformation(code,fields,callback){
   if(typeof code!=='number')throw Object.assign(new TypeError('Expected status code'),{code:'ERR_INVALID_ARG_TYPE'});
   if(!Number.isInteger(code)||code<100||code>=200)throw Object.assign(new RangeError('Expected 1xx status'),{code:'ERR_OUT_OF_RANGE'});
   if(code===101)throw fail('ERR_HTTP_INVALID_STATUS_CODE','Protocol switches require an upgrade');
   if(this.headersSent)throw fail('ERR_HTTP_HEADERS_SENT','Final response already sent');
   const pairs=[];
   for(const [name,value] of Array.isArray(fields)?fields:Object.entries(fields??{})){
    http.validateHeaderName(name);
    for(const item of [].concat(value)){
     http.validateHeaderValue(name,item);
     pairs.push([name,String(item)]);
    }
   }
   if(this._id!==undefined){
    b.rpc('http_information',this._id,code,this.req.httpVersion==='2.0'?markPairs(fields,pairs):pairs);
    if(callback)process.nextTick(callback);
   }else{
    const lines=pairs.map(([key,value])=>key+': '+value+'\r\n').join('');
    this.socket.write('HTTP/1.1 '+code+' '+(STATUS_CODES[code]||'unknown')+'\r\n'+lines+'\r\n','latin1',callback);
   }
  }
  writeContinue(callback){
   if(this._nativeContinue){
    if(this.headersSent)throw fail('ERR_HTTP_HEADERS_SENT','Final response already sent');
    // Body credit requests Hyper's automatic 100 without confirming a write.
    this.req.read(0);
    if(callback)process.nextTick(callback);
    return;
   }else this.writeInformation(100,null,callback);
   this._sent100=true;
  }
  writeProcessing(callback){this.writeInformation(102,null,callback)}
  writeEarlyHints(hints,callback){
   if(!hints||typeof hints!=='object'||Array.isArray(hints))throw Object.assign(TypeError('Expected hints object'),{code:'ERR_INVALID_ARG_TYPE'});
   if(hints.link==null)return;
   const links=[].concat(hints.link);
   if(!links.length)return;
   for(const item of links){
    if(typeof item!=='string'||!/^<[^<>\s]*>(?:;\s*[^\s;=]+(?:=(?:"[^"\r\n]*"|[^;\s]+))?)*$/.test(item)||/[\r\n]/.test(item))
     throw Object.assign(TypeError('Invalid link'),{code:'ERR_INVALID_ARG_VALUE'});
   }
   const link=links.join(', ');
   if(/[^\t\x20-\x7e\x80-\xff]/.test(link))throw fail('ERR_INVALID_CHAR','Invalid character in header content ["Link"]');
   const fields={__proto__:null,Link:link};
   for(const key of Object.keys(hints))if(key!=='link')fields[key]=hints[key];
   this.writeInformation(103,fields,callback);
  }
  writeHeader(...args){return this.writeHead(...args)}
  writeHead(status,message,headers){
   if(this.headersSent)throw fail('ERR_HTTP_HEADERS_SENT','headers already sent');
   if(!Number.isInteger(status)||status<200||status>599)throw fail('ERR_HTTP_INVALID_STATUS_CODE','unsupported final HTTP status');
   if(typeof message==='string')this.statusMessage=message;
   else{this.statusMessage||=STATUS_CODES[status]||'unknown';headers??=message}
   this.statusCode=status;
   if(Array.isArray(headers)){
    const pairs=Array.isArray(headers[0]);
    if(!pairs&&headers.length%2)throw fail('ERR_INVALID_ARG_VALUE','odd header array');
    const entries=pairs?headers:Array.from({length:headers.length/2},(_,i)=>headers.slice(i*2,i*2+2));
    for(const [key] of entries)this.removeHeader(key);
    for(const [key,value] of entries)this.appendHeader(key,value);
   }else if(headers)for(const [key,value] of Object.entries(headers))this.setHeader(key,value);
   if(/[^\t\x20-\x7e\x80-\xff]/.test(this.statusMessage))throw fail('ERR_INVALID_CHAR','Invalid status message');
   if(this.hasHeader('trailer')&&(this.hasHeader('content-length')||this.req.httpVersion==='1.0'||
      (this.hasHeader('transfer-encoding')&&!/\bchunked\b/i.test(this.getHeader('transfer-encoding'))))){
     throw fail('ERR_HTTP_TRAILER_INVALID','Trailers are invalid with this transfer encoding');
   }
   if(this._expect_continue&&(this._nativeContinue?(!this._nativeBodyReceived&&!this.req.complete):!this._sent100)){
    this.shouldKeepAlive=false;
    this.setHeader('Connection','close');
   }
   const pairs=[];for(const {name,value}of this.headers.values())for(const v of [].concat(value))pairs.push([name,String(v)]);
   const owner=responseServers.get(this);
   const server=owner?.server;
   const timeout=server?.keepAliveTimeout;
   if(server&&!this.hasHeader('connection')&&!removedConnections.has(this)&&!this._removedConnection){
    const close=this.shouldKeepAlive===false||this.maxRequestsOnConnectionReached||/(?:^|,)\s*close\s*(?:,|$)/i.test(this.req.headers?.connection||'')||
     ((status===204||status===304)&&/\bchunked\b/i.test(this.getHeader('transfer-encoding')||''));
    pairs.push(['Connection',close?'close':'keep-alive']);
    if(!close&&!this.hasHeader('keep-alive')){
     if(Number.isFinite(timeout)&&timeout>0){
      const max=typeof server.maxRequestsPerSocket==="number"?~~server.maxRequestsPerSocket:0;
      const advertised=this._id!==undefined&&this.req.httpVersion!=='2.0'?Math.min(timeout,2147483647,owner.limit):timeout;
      pairs.push(['Keep-Alive','timeout='+Math.floor(advertised/1000)+(max>0?', max='+max:'')]);
     }
    }
   }
   if(this._id===undefined){
    this._head='HTTP/1.1 '+status+' '+this.statusMessage+'\r\n';
    for(const [key,v] of pairs)this._head+=key+': '+v+'\r\n';
    this._head+='\r\n';
   }else {
    if(this.req.httpVersion==='1.1'&&this.req.method!=='HEAD'&&status!==204&&status!==304&&
       !this.hasHeader('content-length')&&(!this.hasHeader('transfer-encoding')||this.getHeader('transfer-encoding')==='chunked')){
     this._chunked=true;
     this.socket._httpMessage=this;
     if(this.sendDate&&!this.hasHeader('date'))pairs.push(['Date',new Date().toUTCString()]);
     if(!server&&!this.hasHeader('connection')&&!removedConnections.has(this)&&!this._removedConnection){
      const close=this.shouldKeepAlive===false||this.maxRequestsOnConnectionReached||/(?:^|,)\s*close\s*(?:,|$)/i.test(this.req.headers?.connection||'');
      pairs.push(['Connection',close?'close':'keep-alive']);
     }
     if(!this.hasHeader('transfer-encoding'))pairs.push(['Transfer-Encoding','chunked']);
     this._wireHead='HTTP/1.1 '+status+' '+this.statusMessage+'\r\n'
       +pairs.map(([k,v])=>k+': '+v+'\r\n').join('')+'\r\n';
    }
    // Advertise only the requested interval. The grace period is local
    // to this HTTP/1 transport and never changes the header deadline.
    let idle=0;
    if(Number.isFinite(timeout)&&timeout>0){
     const buffer=server.keepAliveTimeoutBuffer;
     const grace=Number.isFinite(buffer)&&buffer>=0?buffer:1000;
     idle=Math.min(2147483647,Math.max(1,Math.floor(timeout+grace)));
    }
    b.rpc('http_head',this._id,status,this.req.httpVersion==='2.0'?markPairs(headers,pairs):pairs,null,true,idle);
    this._pendingHead=true;
   }
   this.headersSent=true;return this
  }
  _implicitHeader(){return this.writeHead(this.statusCode)}
  flushHeaders(){
   if(!this.headersSent)this._implicitHeader();
   if(this._pendingHead){b.rpc('http_flush',this._id);this._pendingHead=false}
  }
  _sendBody(chunk,cb){
   const token=b.nextId();
   this._pending.set(token,require('./async-context.cjs').bind(cb));
   try{
    if(!b.write(this._id,token,chunk))throw fail('EACCES','response closed, revoked or over budget');
    this.flushHeaders();
   }catch(e){this._pending.delete(token);throw e}
  }
  _write(chunk,enc,cb){
   if(this._id===undefined){
    if(!this.socket?.writable)return cb(fail('ERR_SOCKET_CLOSED','No writable socket'));
    if(!this.headersSent)this._implicitHeader();
    const data=this._head?Buffer.concat([Buffer.from(this._head,'latin1'),chunk]):chunk;
    this._head=null;this.socket.write(data,cb);return;
   }
   let failure;
   try{
    if(this._nativeClosed)failure=fail('ECONNRESET','response transport already closed');
    else{
     if(!this.headersSent)this._implicitHeader();
     if(this.socket instanceof RequestSocket&&this.socket.server)this.socket._touch();
     else this.socket._activeAt=performance.now();
     if(this.req.method!=='HEAD'&&this.statusCode!==204&&this.statusCode!==304&&chunk.length!==0){
      if(!this._chunked)return this._sendBody(chunk,cb);
      this.socket.write(this._wireHead+chunk.byteLength.toString(16),'latin1');
      this.socket.write('\r\n');
      this.socket.write(chunk);
      this.socket.write('\r\n',null,cb);
      return;
     }
    }
   }catch(e){failure=e}
   if(failure&&(this._nativeClosed||!b.rpc('http_active',this._id))){
    // Native transport terminated. Mark destroyed before Writable sees the
    // failed callback; unhandled stream error must not kill the generation
    // for an ordinary peer disconnect/revocation. Callback still fails.
    this._nativeClosed=true;this.destroy();
    failure=fail('ECONNRESET','response transport closed before write completion')
   }
   cb(failure)
  }
  _final(cb){try{
    if(!this.headersSent)this._implicitHeader();
    if(this._chunked){
     this.socket.write(this._wireHead+'0\r\n\r\n','latin1',cb);
     this.finished=true;
     return;
    }
    this.flushHeaders();this.finished=true;
    if(this._id!==undefined)b.rpc('http_end',this._id,this._trailers);
    else if((this._expect_continue&&!this._sent100)||(this.statusCode===417&&this.getHeader('connection')==='close')){
     if(this._head)return this.socket.end(this._head,'latin1',cb);
     return this.socket.end(cb);
    }else if(this._head)return this.socket.write(this._head,'latin1',cb);
    cb()}catch(e){cb(e)}}
  _destroy(e,cb){
   if(!this.finished&&this._id!==undefined){
    this.req._abortController?.abort();
    b.rpc('http_abort',this._id,this._http2Reset);
   }
   // Injected Duplex write errors belong to the socket. The write/end
   // callbacks receive the error without a second response error event.
   cb(this._id===undefined&&this.socket?.errored===e?null:e);
  }
  _complete(ok){
   const connection=responseConnections.get(this);
   if(connection){
    responseConnections.delete(this);
    if(this.socket===connection)this.socket=null;
    // A later pipelined request may already own the same transport.
    if(connection.id===this._id&&(!connection._httpMessage||connection._httpMessage===this)){
     connection.id=null;
     connection._httpMessage=null;
     connection._chunk=connection._remaining=connection._delimiter=undefined;
     if(!connection.destroyed){
      connection.setTimeout(0);
      connection._betweenRequests=true;
      if(!ok)connection.destroy();
     }
    }
   }
   if(!this.req.complete&&!this.req.destroyed)this.req.destroy();
   this._nativeClosed=true;const pending=[...this._pending.values()];this._pending.clear();
   // A truly incomplete response is a transport close, not an unhandled
   // application exception. Preserve error callbacks (including buffered
   // writes), and let Writable emit its single close after destruction.
   if((pending.length||!ok&&!this.finished)&&!this.destroyed)this.destroy();
   for(const cb of pending)cb(fail('ECONNRESET','response ended before write completion'));
   if(!connection&&!this.socket.destroyed){this.socket.destroyed=true;this.socket.readable=this.socket.writable=false;this.socket.emit('close',!ok)}
   if(!this.destroyed&&this.writableFinished)this.destroy()
  }
 }
 Object.assign(ServerResponse.prototype,{statusCode:200,statusMessage:undefined});
 class Server extends EventEmitter{
  constructor(options,listener){super();if(typeof options==='function'){listener=options;options={}}this.options=options||{};this._validation=validationFlags(this.options);
   Object.assign(this,require('./http-options.ts').serverTimeouts(this.options));
   const accept=this.options.shouldUpgradeCallback;
   if(accept!==undefined&&typeof accept!=='function')
    throw Object.assign(TypeError('Expected options.shouldUpgradeCallback to be a function'),{code:'ERR_INVALID_ARG_TYPE'});
   this.shouldUpgradeCallback=accept??function(){return this.listenerCount('upgrade')>0};
   this.timeout=0;this.maxRequestsPerSocket=0;this._connections=new Set();this._incoming=new Map();
   this.on('connection',socket=>{
     if(!(socket instanceof RequestSocket))this._acceptDuplex(socket);
   });
   this.listening=false;this._address=null;this._id=null;if(listener)this.on('request',listener)}
  #requestsPerConnection=new Map();
  #starting=false;
  #listenGeneration;
  #closeGeneration={};
  #emittingClose;
  #emitClose(generation){
   if(this.#closeGeneration===generation)this.#closeGeneration={};
   const previous=this.#emittingClose;
   this.#emittingClose=generation;
   try{this.emit('close')}finally{this.#emittingClose=previous}
  }
  #onClose(generation,cb,running){
   const onClose=()=>{
    if(this.#emittingClose!==generation)return;
    this.removeListener('close',onClose);
    if(running)cb.call(this);
    else cb(fail('ERR_SERVER_NOT_RUNNING','server is not running'));
   };
   if(running)onClose.listener=cb;
   this.on('close',onClose);
  }
  #addListening(generation,key,listener){
   generation[key]=listener;
   try{
    if(key==='notify')this.once('listening',listener);
    else this.on('listening',listener);
   }catch(error){
    if(this.#listenGeneration===generation){
     try{this.close()}catch{/* Keep the original registration error. */}
    }
    try{this.removeListener('listening',listener)}catch{}
    throw error;
   }
   // A newListener hook can close the server before insertion.
   if(this.#listenGeneration!==generation)this.removeListener('listening',listener);
  }
  #clearListening(generation){
   const {listener,notify}=generation;
   generation.listener=generation.notify=undefined;
   try{if(listener)this.removeListener('listening',listener)}
   finally{if(notify)this.removeListener('listening',notify)}
  }
  #releaseListen(generation){
   if(!generation)return;
   if(this.#listenGeneration===generation)this.#listenGeneration=undefined;
   const {watch}=generation;
   generation.watch=undefined;
   // A custom signal remover must not interrupt native teardown.
   try{watch?.[Symbol.dispose]()}catch{}
   this.#clearListening(generation);
  }
  listen(port=0,host,callback){
   if(this._id!==null||this.#starting)throw fail('ERR_SERVER_ALREADY_LISTEN','server already listening');
   const generation={watch:undefined,listener:undefined,notify:undefined,aborted:false};
   this.#starting=true;
   try{
    return this.#listen(port,host,callback,generation);
   }finally{
    this.#starting=false;
    if(this.#listenGeneration!==generation)this.#releaseListen(generation);
   }
  }
  #listen(port,host,callback,generation){
   if(typeof port==='function'){callback=port;port=0}
   let options=typeof port==='object'&&port!==null?port:undefined;
   const handle=options instanceof bound.BoundSocket?options:options?.handle;
   let binding;
   if(handle!=null){
    if(!(handle instanceof bound.BoundSocket)){
     throw Object.assign(TypeError('Expected a BoundSocket handle'),{code:'ERR_INVALID_ARG_TYPE'});
    }
    binding=bound.reserved(handle);
    if(!binding)throw fail('ERR_SOCKET_HANDLE_ADOPTED','The bound socket has already been adopted by a server or socket');
    // Adopt the reserved endpoint exclusively. Other wrapper options are ignored.
    const {address}=binding;
    options=typeof address==='string'?{__proto__:null,path:address}:{__proto__:null,host:address.address,port:address.port};
   }else if(options?.fd!==undefined||options?._handle!==undefined){
    throw fail('ENOTSUP','Listening on an external handle is unavailable');
   }
   const signal=options?.signal;
   const channel=!binding&&b.clusterEvents.get(0);
   const announce=channel&&!options?.exclusive&&options?.reusePort!==true;
   const path=typeof port==='string'&&!/^\d+$/.test(port)?port:options?.path;
   if(options){callback=typeof host==='function'?host:callback;host=options.host;port=options.port}
   if(typeof host==='function'){callback=host;host=undefined}
   if(typeof port==='string'&&/^\d+$/.test(port))port=Number(port);
   if(path===undefined&&(!Number.isInteger(port)||port<0||port>65535))throw fail('ERR_SOCKET_BAD_PORT','invalid or unsupported listener port');
   let a;
   const http2=!!this._http2;
   if(path!==undefined&&http2)throw fail('ENOTSUP','Unix HTTP/2 unavailable');
   if(callback!=null&&typeof callback!=='function'){
    throw Object.assign(TypeError('The "listener" argument must be of type function'),{code:'ERR_INVALID_ARG_TYPE'});
   }
   if(signal!==undefined){
    generation.watch=addAbortListener(signal,()=>{
     generation.aborted=true;
     if(this.#listenGeneration===generation&&this.listening)this.close();
    });
    // An overridden addEventListener may have aborted before subscribing.
    if(signal.aborted)generation.aborted=true;
   }
   const tls=!!this._tls,headers=this.headersTimeout;
   const timeout=path===undefined?this.requestTimeout:undefined;
   const validation=this._validation;
   const config=http2?{settings:this._h2Settings,reservation:binding?.id}:binding?.id;
   if(binding)bound.transfer(handle,this);
   try{
    a=path!==undefined
     ?b.rpc('unix_listen',path,false,tls,headers,validation,binding?.id)
     :b.rpc('server_listen',host||'127.0.0.1',port,tls,false,http2,headers,timeout,validation,config);
    if(binding)bound.consumed(this);
   }catch(e){
    if(binding)try{bound.release(this)}catch{/* Preserve the original listen failure. */}
    if(e?.code!=='EADDRINUSE')throw e;
    queueMicrotask(()=>this.emit('error',e));return this;
   }
   // Hyper enforces the hard I/O deadlines. Track application-level
   // inactivity on live, parsed requests until the transport closes.
   let timer;
   try{
    timer=setInterval(()=>{
     const now=performance.now();
     for(const socket of this._connections){
      if(socket._timeoutMs||!socket.timeout||now-socket._activeAt<socket.timeout)continue;
      socket._activeAt=now;
      const handled=socket.emit('timeout');
      if(!this.emit('timeout',socket)&&!handled)socket.destroy();
     }
    },Math.max(1,Math.min(this.connectionsCheckingInterval,2147483647)));
    timer.unref();
    if(this._unref)b.rpc('server_ref',a.id,false);
    this[checkingInterval]=timer;
   }catch(e){
    try{if(timer!==undefined)clearInterval(timer)}catch{}
    try{b.rpc('server_close',a.id)}catch{}
    throw e;
   }
   this._id=a.id;this._address=binding?.address??a.path??{address:a.address,port:a.port,family:a.family};this.listening=true;b.servers.set(a.id,this);
   this.#listenGeneration=generation;
   this.#closeGeneration={};
   if(callback&&!generation.aborted){
    let fired=false;
    const onListening=(...args)=>{
     if(fired||this.#listenGeneration!==generation)return;
     fired=true;
     generation.listener=undefined;
     this.removeListener('listening',onListening);
     return Reflect.apply(callback,this,args);
    };
    onListening.listener=callback;
    this.#addListening(generation,'listener',onListening);
   }
   // cluster._getServer registers after the listen callback, so an earlier
   // listener can close the socket before the primary is notified.
   if(announce&&a.path===undefined&&this.#listenGeneration===generation&&!generation.aborted){
    const notify=()=>{
     if(generation.notify!==notify)return;
     generation.notify=undefined;
     if(this.#listenGeneration!==generation||generation.aborted||!this.listening||this.#closeGeneration.closing)return;
     if(b.clusterEvents.get(0)===channel)require('./cluster-channel.ts').notifyListening(a);
    };
    this.#addListening(generation,'notify',notify);
   }
   queueMicrotask(()=>{
    if(this.#listenGeneration!==generation||!this.listening)return;
    if(generation.aborted){this.close();return}
    try{this.emit('listening')}
    catch(error){
     try{this.#clearListening(generation)}catch{/* Keep the first listener failure. */}
     throw error;
    }
    this.#clearListening(generation);
   });
   return this
  }
  setTimeout(ms,cb){
   if(!Number.isSafeInteger(ms)||ms<0)throw fail('ERR_OUT_OF_RANGE','Invalid server timeout');
   if(cb)this.on('timeout',cb);
   this.timeout=ms;
   return this
  }
  ref(){this._unref=false;if(this._id!==null&&b.servers.get(this._id)===this)b.rpc('server_ref',this._id,true);return this}
  unref(){this._unref=true;if(this._id!==null&&b.servers.get(this._id)===this)b.rpc('server_ref',this._id,false);return this}
  address(){
   const address=this._address;
   if(typeof address==='string')return address;
   // The host keeps the listener ID while existing connections drain.
   return address===null||this.#closeGeneration.closing?null:{...address};
  }
  getConnections(callback){
   const id=this._id;
   const count=id!==null&&b.servers.get(id)===this?b.rpc('http_get_connections',id):0;
   process.nextTick(callback,null,count);
   return this;
  }
  closeAllConnections(){if(this._id!==null)b.rpc('http_close_connections',this._id,false)}
  closeIdleConnections(){if(this._id!==null)b.rpc('http_close_connections',this._id,true)}
  close(cb){return this.#close(cb)}
  #close(cb){
   const generation=this.#closeGeneration;
   const running=this._id!==null&&!generation.closing;
   if(running){
    b.rpc('server_close',this._id);
    this.listening=false;
   }
   const schedule=this._id===null&&!generation.closing;
   generation.closing=true;
   if(schedule)process.nextTick(()=>this.#emitClose(generation));
   const listenGeneration=this.#listenGeneration;
   try{
    if(typeof cb==='function')this.#onClose(generation,cb,running);
   }finally{
    if(running)this.#releaseListen(listenGeneration);
   }
   return this;
  }
  async [Symbol.asyncDispose](){
   // Secure HTTP/2 inherits net.Server disposal. Plain HTTP/2 calls the
   // base close directly, while HTTP and HTTPS dispatch to this.close.
   if(this._http2&&this._tls&&(this._id===null||this.#closeGeneration.closing))return;
   if(this._http2&&!this._tls){
    await new Promise((resolve,reject)=>{
     this.#close(err=>err?reject(err):resolve());
    });
    return;
   }
   await Reflect.apply(promisify(this.close),this,[]);
  }
  _watchTimeout(req,res,socket=req.socket){
   // Native HTTP/1 sockets outlive their individual requests. Injected
   // Duplex streams retain their single request until the socket closes.
   const native=socket instanceof RequestSocket;
   if(native)socket.server=this;
   const onTimeout=()=>{
    const current=native?socket._httpMessage:res;
    const input=native?current?.req:req;
    const incoming=input&&!input.complete&&input.emit('timeout',socket);
    const outgoing=current?.socket===socket&&current.emit('timeout',socket);
    if(!this.emit('timeout',socket)&&!incoming&&!outgoing)socket.destroy();
   };
   const release=()=>{
    if(native){
     connectionWatch.delete(socket);
     this._connections.delete(socket);
     socket.setTimeout(0);
    }
    socket.removeListener('timeout',onTimeout);
    socket.removeListener('close',release);
   };
   if(native)connectionWatch.set(socket,release);
   socket.prependListener('timeout',onTimeout);
   socket.once('close',release);
   if(native||this.timeout)socket.setTimeout(socket.timeout??this.timeout);
  }
  // An application may hand an already accepted Duplex to the HTTP
  // server. Native listeners always go through Hyper. This bounded parser
  // handles a single message without assuming any native socket handle.
  _acceptDuplex(socket){
   const {HTTPParser}=require('http-parser-js');
   const parser=new HTTPParser(HTTPParser.REQUEST);
   parser.maxHeaderSize=16384;
   let req,res,bytes=0,headerBytes=0,handoff,detached=false,parseFailure;
   const detach=()=>{
    detached=true;
    socket.removeListener('data',onData);
    socket.removeListener('error',failRequest);
    socket.removeListener('close',onClose);
   };
   const failRequest=err=>{
    if(detached)return;
    detach();
    if(req&&!req.complete)req.destroy();
    res?.destroy();
    if(!this.emit('clientError',err,socket))socket.destroy();
   };
   const rejectRequest=err=>{parseFailure=err;throw err};
   // Chunk extension lines and trailers are retained outside the decoded
   // body. Limit the parser's window before it can append a split line.
   const consumeLine=parser.consumeLine;
   let trailerBytes=0;
   parser.consumeLine=function(){
    const trailer=this.state==='BODY_CHUNKTRAILERS';
    if(!trailer&&this.state!=='BODY_CHUNKHEAD'&&this.state!=='BODY_CHUNKEMPTYLINE')
     return consumeLine.call(this);
    const start=this.offset,end=this.end;
    const remaining=16384-(trailer?trailerBytes:this.line.length);
    this.end=Math.min(end,start+remaining);
    try{
     const line=consumeLine.call(this);
     if(trailer)trailerBytes+=this.offset-start;
     if(line===undefined&&this.offset<end)
      rejectRequest(fail('HPE_HEADER_OVERFLOW','max header size exceeded'));
     return line;
    }finally{this.end=end}
   };
   parser[HTTPParser.kOnHeadersComplete]=info=>{
    if(req)rejectRequest(fail('ENOTSUP','Expected one HTTP request'));
    if(headerBytes+parser.offset>16384)rejectRequest(fail('HPE_HEADER_OVERFLOW','max header size exceeded'));
    req=new (this.options.IncomingMessage||IncomingMessage)(socket);
    req.socket=socket;
    req.method=HTTPParser.methods[info.method];
    req.url=info.url;
    req.httpVersionMajor=info.versionMajor;req.httpVersionMinor=info.versionMinor;
    req.httpVersion=info.versionMajor+'.'+info.versionMinor;
    req.rawHeaders=info.headers.slice();
    req.joinDuplicateHeaders=!!this.options.joinDuplicateHeaders;
    const missingHost=req.httpVersion==='1.1'&&this.options.requireHostHeader!==false&&!req.headers.host;
    req.upgrade=!!info.upgrade&&!missingHost;
    if(req.upgrade){
     req.upgrade=req.method==='CONNECT'||req.rawHeaders.some((name,i)=>
      i%2===0&&name.toLowerCase()==='connection'&&/(?:^|,)[ \t]*upgrade[ \t]*(?:,|$)/i.test(req.rawHeaders[i+1]));
     if(req.upgrade&&req.method!=='CONNECT')req.upgrade=!!this.shouldUpgradeCallback(req);
     if(req.upgrade){
      handoff=req.method==='CONNECT'?'connect':'upgrade';
      return 2;
     }
     // http-parser-js disabled chunked framing before asking us whether
     // to switch protocols. A declined upgrade is still an HTTP request.
     for(let i=0;i<req.rawHeaders.length;i+=2){
      if(req.rawHeaders[i].toLowerCase()==='transfer-encoding')
       parser.isChunked=req.rawHeaders[i+1].toLowerCase()==='chunked';
     }
    }
    res=new (this.options.ServerResponse||ServerResponse)(req);res._validation=this._validation;
    if(socket.setTimeout)this._watchTimeout(req,res);
    traceRequest(this,req,res);
    if(missingHost){
     res.writeHead(400,{Connection:'close'});res.end();return info.upgrade?2:undefined;
    }
    dispatchRequest(this,req,res,false);
   };
   parser[HTTPParser.kOnBody]=(data,start,length)=>{
    bytes+=length;
    if(bytes>1024*1024)rejectRequest(fail('EFBIG','Request body limit'));
    if(!req.push(data.subarray(start,start+length)))socket.pause();
   };
   parser[HTTPParser.kOnHeaders]=fields=>req._receiveTrailers(fields.slice());
   parser[HTTPParser.kOnMessageComplete]=()=>{
    req.complete=true;
    req.push(null);
    socket.removeListener('data',onData);
   };
   const onData=data=>{
    if(detached)return;
    const chunk=Buffer.isBuffer(data)?data:Buffer.from(data);
    let cursor=0;
    // On message completion the parser switches back to header accounting.
    // Keep each execute below its reset limit even for a large final body.
    while(cursor<chunk.length&&!detached&&!req?.complete){
     const part=chunk.subarray(cursor,cursor+65536);
     let used;
     try{used=parser.execute(part)}catch(err){
      if(!parseFailure||err!==parseFailure)throw err;
      return failRequest(err);
     }
     if(used instanceof Error)return failRequest(used);
     if(!used)return failRequest(fail('HPE_INVALID_CONSTANT','Invalid HTTP request'));
     cursor+=used;
     if(!req)headerBytes+=used;
    }
    if(detached||!handoff||socket.destroyed)return;
    detach();
    if(!this.listenerCount(handoff)){socket.destroy();return}
    socket.readableFlowing=null;
    this.emit(handoff,req,socket,chunk.subarray(cursor));
   };
   const onClose=()=>{
    detach();
    if(req&&!req.complete)req.destroy();
    if(res&&!res.writableFinished)res.destroy();
   };
   socket.once('error',failRequest);
   socket.once('close',onClose);
   socket.on('data',onData);
  }
  _connected(key,info){
   const socket=new RequestSocket(null,info);
   if(!this._http2){
    socket._connection=key;
    this._incoming.set(key,socket);
    this.#requestsPerConnection.set(key,0);
    this._connections.add(socket);
    this._watchTimeout(null,null,socket);
   }
   this.emit('connection',socket);
   if(this._http2)this._session(key,socket);
  }
  _disconnected(key){
   this.#requestsPerConnection.delete(key);
   const socket=this._incoming.get(key);
   this._incoming.delete(key);
   if(socket)connectionWatch.get(socket)?.();
   if(socket&&!socket.destroyed){socket.destroyed=true;socket.readable=socket.writable=false;socket.emit('close',false)}
  }
  _closed(){
   const generation=this.#closeGeneration;
   generation.closing=true;
   this.#releaseListen(this.#listenGeneration);
   for(const k of this._incoming.keys())this._disconnected(k);
   this.#requestsPerConnection.clear();
   clearInterval(this[checkingInterval]);
   for(const socket of this._connections)if(socket._timeoutMs)socket.setTimeout(0);
   this._connections.clear();
   this.listening=false;
   // Retain the last successful pipe name only until the next listen.
   if(typeof this._address!=='string')this._address=null;
   this._id=null;
   this.#emitClose(generation);
  }
  _pushResponse(output,m,fields,callback){
   const [id,streamId]=b.rpc('h2_push',output._id,fields);
   const rawHeaders=Object.entries(fields).filter(([key])=>!key.startsWith(':')).flat();
   this._request(id,{...m,streamId,rawHeaders,method:fields[':method']||'GET',
    url:fields[':path']||'/',body:0,streaming:false,pushed:callback});
  }
  _request(id,m){
   const incoming=this._incoming.get(m.connection);
   if(!this._http2&&(!this.#requestsPerConnection.has(m.connection)||incoming?.destroyed||incoming?._endedBeforeRequest)){
    b.rpc('http_abort',id);return;
   }
   const req=new (this.options.IncomingMessage||IncomingMessage)();
   if(!this._http2&&(incoming?.destroyed||incoming?._endedBeforeRequest)){
    b.rpc('http_abort',id);return;
   }
   if(m.upgrade&&incoming){
    // The upgrade stream now owns the transport. Retire the HTTP facade
    // without ending or aborting the transferred connection.
    this._incoming.delete(m.connection);
    connectionWatch.get(incoming)?.();
    incoming._connection=undefined;
    incoming.id=null;
    incoming._httpMessage=null;
    incoming.readable=incoming.writable=false;
    incoming.destroyed=true;
   }
   req.socket=m.upgrade?new UpgradeSocket(id,m):incoming||new RequestSocket(id,m);
   req.socket.id=id;
   if(!this._http2)req.socket._connection=m.connection;
   req.method=m.method;req.url=m.url;req.httpVersion=m.version;[req.httpVersionMajor,req.httpVersionMinor]=m.version.split('.').map(Number);
   req.rawHeaders=m.rawHeaders;
   req.joinDuplicateHeaders=!!this.options.joinDuplicateHeaders;
   if(m.upgrade){req.complete=true;req.push(null);b.sockets.set(id,req.socket);if(!this.emit('upgrade',req,req.socket,Buffer.alloc(0))){b.sockets.delete(id);req.socket.destroy()}return}
   const res=new (this.options.ServerResponse||ServerResponse)(req);res._validation=this._validation;b.responses.set(id,res);
   const data=m.body?b.read(id,m.body):null;if(m.body&&!data){b.rpc('http_abort',id);b.responses.delete(id);return}
   const socket=req.socket;
   if(this._http2)socket.setTimeout(this.timeout);
   else{
    if(req.httpVersion==='1.1'){
     // Hyper fixes the next header deadline when accepting the connection.
     const limit=m.headerDeadlineMs;
     responseServers.set(res,{server:this,limit:Number.isFinite(limit)&&limit>0?limit:2147483647});
    }
    if(incoming){
     responseConnections.set(res,socket);
     if(socket._betweenRequests){
      socket._betweenRequests=false;
      if(!socket.timeout)socket.setTimeout(this.timeout);
     }
     socket._touch();
    }else this._watchTimeout(req,res);
   }
   if(!incoming){
    this._connections.add(socket);
    socket.once('close',()=>this._connections.delete(socket));
   }
   if(m.streaming){
    req._read=()=>{if(!req.complete&&!b.rpc('http_read',id))req.destroy()};
    req.once('close',()=>{if(!req.complete)b.rpc('http_abort',id)});
   }else{
    req.complete=true;if(m.rawTrailers?.length)req._receiveTrailers(m.rawTrailers);if(data)req.push(Buffer.from(data.buffer,data.byteOffset,data.byteLength));req.push(null);
   }
   if(this._http2)return this.dispatch(req,res,m);
   traceRequest(this,req,res);
   if(req.httpVersion==='1.1'&&this.options.requireHostHeader!==false&&!req.headers.host){
    res.writeHead(400,{Connection:'close'});res.end();return;
   }
   if(req.httpVersion==='1.1'){
    const limit=this.maxRequestsPerSocket;
    if(typeof limit==='number'&&limit>0&&this.#requestsPerConnection.has(m.connection)){
     const count=this.#requestsPerConnection.get(m.connection)+1;
     this.#requestsPerConnection.set(m.connection,count);
     res.maxRequestsOnConnectionReached=count>=limit;
     if(count>limit){
      this.emit('dropRequest',req,socket);
      res.writeHead(503);res.end();return;
     }
    }
   }
   dispatchRequest(this,req,res,!!m.nativeContinue);
  }
 }
 const callable=new Proxy(Server,{apply(target,_receiver,args){return Reflect.construct(target,args)}});
 Object.defineProperty(Server.prototype,'constructor',{value:callable,writable:true,configurable:true});
 return {Server:callable,ServerResponse,createServer:(options,listener)=>new Server(options,listener)}
};
