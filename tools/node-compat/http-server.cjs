// Node API semantics only. The trusted native provider owns listening,
// HTTP framing, connection lifecycle, quotas, and revocation.
const {EventEmitter}=require('events'),{Buffer}=require('buffer'),b=require('./bridge.cjs');
const fail=(code,message)=>Object.assign(Error(message),{code});
module.exports=function install(http){
 const {IncomingMessage,OutgoingMessage,STATUS_CODES}=http;
 class RequestSocket extends EventEmitter{
  constructor(id,m){super();this.id=id;this.destroyed=false;this.readable=true;this.writable=true;
   for(const k of ['remoteAddress','remotePort','localAddress','localPort','encrypted'])this[k]=m[k];
   this.remoteFamily=m.remoteAddress.includes(':')?'IPv6':'IPv4';this.localFamily=m.localAddress.includes(':')?'IPv6':'IPv4'}
  resume(){return this}
  destroy(e){if(!this.destroyed){this.destroyed=true;this.writable=this.readable=false;b.rpc('http_abort',this.id);if(e&&this.listenerCount('error'))this.emit('error',e);this.emit('close',!!e)}return this}
  setTimeout(){throw fail('ENOTSUP','per-socket HTTP timeout is not configurable')}
 }
 class UpgradeSocket extends (require('./net.cjs').Socket){
  constructor(id,m){super({allowHalfOpen:false});this._id=id;this._upgraded=false;this.pending=false;for(const k of ['remoteAddress','remotePort','localAddress','localPort','encrypted'])this[k]=m[k]}
  _read(){if(this._upgraded)super._read();else this._wantRead=true}
  _write(chunk,enc,cb){if(this._upgraded){super._write(chunk,enc,cb);return}
   try{
    const raw=Buffer.from(chunk).toString('latin1'),end=raw.indexOf('\r\n\r\n');
    if(end<0||raw.length>16384)throw fail('EINVAL','unsupported upgrade handshake framing');
    const lines=raw.slice(0,end).split('\r\n');const status=Number(/^HTTP\/1\.1 (\d{3})(?: |$)/.exec(lines.shift())?.[1]);
    const headers=lines.map(line=>{const i=line.indexOf(':');if(i<=0)throw fail('EINVAL','invalid upgrade header');return [line.slice(0,i),line.slice(i+1).trim()]});
    if(status===101&&end+4===raw.length){b.rpc('http_head',this._id,101,headers);this._upgraded=true;if(this._wantRead)super._read();cb()}
    else if(status>=400&&status<=599){b.rpc('http_head',this._id,status,headers,raw.slice(end+4));this._rejected=true;cb()}
    else throw fail('EINVAL','unsupported upgrade response')
   }catch(e){b.rpc('http_abort',this._id);cb(e)}
  }
  _destroy(e,cb){if(!this._upgraded&&!this._rejected&&this._id!==null)b.rpc('http_abort',this._id);super._destroy(e,cb)}
 }
 class ServerResponse extends OutgoingMessage{
  constructor(req){super();this.req=req;this.socket=req.socket;this.statusCode=200;this.statusMessage=undefined;this.sendDate=true;this.finished=false;this._pending=new Map();this._id=req.socket.id;this._nativeClosed=false}
  get connection(){return this.socket}
  appendHeader(name,value){const prev=this.getHeader(name);return this.setHeader(name,prev===undefined?value:[].concat(prev,value))}
  writeHead(status,message,headers){
   if(this.headersSent)throw fail('ERR_HTTP_HEADERS_SENT','headers already sent');
   if(!Number.isInteger(status)||status<200||status>599)throw fail('ERR_HTTP_INVALID_STATUS_CODE','unsupported final HTTP status');
   this.statusCode=status;if(typeof message==='string')this.statusMessage=message;else headers=message;
   if(headers){if(Array.isArray(headers)){if(headers.length%2)throw fail('EINVAL','odd header array');for(let i=0;i<headers.length;i+=2)this.appendHeader(headers[i],headers[i+1])}else for(const [k,v]of Object.entries(headers))this.setHeader(k,v)}
   const pairs=[];for(const {name,value}of this.headers.values())for(const v of [].concat(value))pairs.push([name,String(v)]);
   b.rpc('http_head',this._id,status,pairs);this.headersSent=true;return this
  }
  _implicitHeader(){return this.writeHead(this.statusCode)}
  flushHeaders(){if(!this.headersSent)this._implicitHeader()}
  _write(chunk,enc,cb){
   let failure,pendingId;
   try{
    if(this._nativeClosed)failure=fail('ECONNRESET','response transport already closed');
    else{
     if(!this.headersSent)this._implicitHeader();
     if(this.req.method!=='HEAD'&&this.statusCode!==204&&this.statusCode!==304&&chunk.length!==0){
      pendingId=b.nextId();this._pending.set(pendingId,require('./async-context.cjs').bind(cb));
      if(b.write(this._id,pendingId,chunk))return;
      this._pending.delete(pendingId);failure=fail('EACCES','response closed, revoked or over budget')
     }
    }
   }catch(e){if(pendingId!==undefined)this._pending.delete(pendingId);failure=e}
   if(failure&&(this._nativeClosed||!b.rpc('http_active',this._id))){
    // Native transport terminated. Mark destroyed before Writable sees the
    // failed callback; unhandled stream error must not kill the generation
    // for an ordinary peer disconnect/revocation. Callback still fails.
    this._nativeClosed=true;this.destroy();
    failure=fail('ECONNRESET','response transport closed before write completion')
   }
   cb(failure)
  }
  _final(cb){try{if(!this.headersSent)this._implicitHeader();b.rpc('http_end',this._id);this.finished=true;cb()}catch(e){cb(e)}}
  _destroy(e,cb){if(!this.finished)b.rpc('http_abort',this._id);cb(e)}
  _complete(ok){
   this._nativeClosed=true;const pending=[...this._pending.values()];this._pending.clear();
   // A truly incomplete response is a transport close, not an unhandled
   // application exception. Preserve error callbacks (including buffered
   // writes), and let Writable emit its single close after destruction.
   if((pending.length||!ok&&!this.finished)&&!this.destroyed)this.destroy();
   for(const cb of pending)cb(fail('ECONNRESET','response ended before write completion'));
   if(!this.socket.destroyed){this.socket.destroyed=true;this.socket.readable=this.socket.writable=false;this.socket.emit('close',!ok)}
   if(!this.destroyed)this.emit('close')
  }
 }
 class Server extends EventEmitter{
  constructor(options,listener){super();if(typeof options==='function'){listener=options;options={}}this.options=options||{};this.listening=false;this._address=null;this._id=null;if(listener)this.on('request',listener)}
  listen(port,host,callback){
   if(this._id!==null)throw fail('ERR_SERVER_ALREADY_LISTEN','server already listening');
   if(typeof port==='object'&&port!==null){callback=typeof host==='function'?host:callback;host=port.host;port=port.port}
   if(typeof host==='function'){callback=host;host=undefined}
   if(typeof port==='string'&&/^\d+$/.test(port))port=Number(port);
   if(!Number.isInteger(port)||port<0||port>65535)throw fail('ERR_SOCKET_BAD_PORT','invalid or unsupported listener port');
   const a=b.rpc('server_listen',host||'127.0.0.1',port,!!this._tls);
   this._id=a.id;this._address={address:a.address,port:a.port,family:a.family};this.listening=true;b.servers.set(a.id,this);
   if(callback)this.once('listening',callback);queueMicrotask(()=>{if(this.listening)this.emit('listening')});return this
  }
  setTimeout(ms,cb){if(ms!==0||cb!==undefined)throw fail('ENOTSUP','custom server timeout not installed; host deadlines apply');this.timeout=0;return this}
  address(){return this._address}
  close(cb){if(this._id===null){if(cb)queueMicrotask(()=>cb(fail('ERR_SERVER_NOT_RUNNING','server is not running')));return this}if(cb)this.once('close',cb);b.rpc('server_close',this._id);this.listening=false;return this}
  _closed(){this.listening=false;this._address=null;this._id=null;this.emit('close')}
  _request(id,m){
   const req=new IncomingMessage();req.socket=m.upgrade?new UpgradeSocket(id,m):new RequestSocket(id,m);req.method=m.method;req.url=m.url;req.httpVersion=m.version;[req.httpVersionMajor,req.httpVersionMinor]=m.version.split('.').map(Number);
   req.rawHeaders=m.rawHeaders;req.headers=Object.create(null);
   for(let i=0;i<m.rawHeaders.length;i+=2){const k=m.rawHeaders[i].toLowerCase(),v=m.rawHeaders[i+1];if(k==='set-cookie')req.headers[k]=[].concat(req.headers[k]||[],v);else if(req.headers[k]===undefined)req.headers[k]=v;else req.headers[k]+=(k==='cookie'?'; ':', ')+v}
   if(m.upgrade){req.complete=true;req.push(null);b.sockets.set(id,req.socket);if(!this.emit('upgrade',req,req.socket,Buffer.alloc(0))){b.sockets.delete(id);req.socket.destroy()}return}
   const res=new ServerResponse(req);b.responses.set(id,res);
   const data=m.body?b.read(id,m.body):null;if(m.body&&!data){b.rpc('http_abort',id);b.responses.delete(id);return}
   req.complete=true;if(data)req.push(Buffer.from(data.buffer,data.byteOffset,data.byteLength));req.push(null);
   if(!this.emit('request',req,res)){res.statusCode=404;res.end()}
  }
 }
 return {Server,ServerResponse,createServer:(options,listener)=>new Server(options,listener)}
};
