const {Duplex}=require('stream');
const {EventEmitter}=require('events');
const {Buffer}=require('buffer');
const b=require('./bridge.cjs'),timers=require('./timers.cjs'),context=require('./async-context.cjs');
const {route}=require('./http-proxy.ts');
const addresses=require('./net-address.ts');
const dns=require('./dns.cjs').promises;
function error(reason,code){
 return Object.assign(new Error(reason),{code:code||(String(reason).startsWith('EACCES')?'EACCES':'ECONNRESET')});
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
function portNumber(port){
 if((typeof port!=='number' && typeof port!=='string') || String(port).trim()==='' ||
    !Number.isInteger(+port) || +port<0 || +port>65535) throw error('invalid port','ERR_SOCKET_BAD_PORT');
 return Number(port);
}
class Socket extends Duplex{
 constructor(opts={}){
  super({allowHalfOpen:!!opts.allowHalfOpen,autoDestroy:true});
  this._scope=context.snapshot();
  this._id=null;
  this.connecting=false;
  this.pending=true;
  this._wantRead=false;
  this._writes=new Map();
  this._timeout=null;
  this._timeoutMs=0;
  this.bytesRead=0;
  this.bytesWritten=0;
 }
 connect(port,host,cb){
  let o;
  if(typeof port==='object'){o=port;cb=typeof host==='function'?host:cb}
  else if(typeof port==='string'&&!/^\d+$/.test(port)){o={path:port};cb=typeof host==='function'?host:cb}
  else{o={port,host:typeof host==='string'?host:undefined};cb=typeof host==='function'?host:cb}
  if(cb)this.once('connect',cb);
  return this._connect(o,null);
 }
 _connect(o,name,ca){
  if(o.autoSelectFamily!==undefined&&typeof o.autoSelectFamily!=='boolean'){
   throw Object.assign(TypeError('autoSelectFamily must be of type boolean'),{code:'ERR_INVALID_ARG_TYPE'});
  }
  this._attemptTimeout=o.autoSelectFamilyAttemptTimeout===undefined?attemptTimeout:checkedAttemptTimeout(o.autoSelectFamilyAttemptTimeout);
  if(this.connecting||this._id!==null)throw error('socket already connected','ERR_SOCKET_ALREADY_BOUND');
  this._scope=context.snapshot();
  if(o.path!==undefined){
   this.connecting=true;
   try{
    this._id=b.rpc('unix_connect',o.path,name,ca);
    b.sockets.set(this._id,this);
    if(this._wantRead)this._read();
   }catch(e){queueMicrotask(()=>this.destroy(e))}
   return this;
  }
  this.remotePort=portNumber(o.port);
  this.connecting=true;
  const host=o.host||'127.0.0.1';
  const open=(ip,family)=>{
   if(this.destroyed)return;
   const type=family===6?'IPv6':'IPv4';
   if(o.blockList?.check(ip,type))throw error('IP address blocked','ERR_IP_BLOCKED');
   this.remoteAddress=ip;
   this.remoteFamily=type;
   this._id=b.rpc('connect',ip,this.remotePort,name,name!==null,false,ca,o.localAddress,o.rejectUnauthorized===false,null,o[route]);
   b.sockets.set(this._id,this);
   if(this._wantRead)this._read();
  };
  const family=addresses.isIP(host);
  if(family){
   try{open(host,family)}catch(e){queueMicrotask(()=>this.destroy(e))}
  }else{
   // Resolving a name never grants TCP. Each address is rechecked by the host.
   const all=(o.autoSelectFamily??selectFamily)&&!o.family&&!o.localAddress;
   const resolve=o.lookup===undefined
    ?dns.lookup(host,{family:o.family,all}).then(value=>Array.isArray(value)?value:[value])
    :new Promise((resolve,reject)=>{
      o.lookup(host,{family:o.family||0,hints:o.hints||0,all},(err,value,family)=>{
       if(err){reject(err);return}
       resolve(Array.isArray(value)?value:[{address:value,family}]);
      });
    });
   this._resolving=resolve.then(rows=>{
    if(!rows.length)throw error('No addresses returned by lookup','ENOTFOUND');
    if(this.destroyed)return;
    for(const [i,row] of rows.entries()){
     if(!row||!row.family||addresses.isIP(row.address)!==row.family)throw error('Invalid address returned by lookup','ERR_INVALID_IP_ADDRESS');
     this.emit('lookup',null,row.address,row.family,host);
     try{open(row.address,row.family);return}catch(e){
      if(i===rows.length-1||e.code!=='EACCES')throw e;
     }
    }
   },e=>{
    if(!this.destroyed)this.emit('lookup',e,undefined,undefined,host);
    throw e;
   });
   this._resolving.then(()=>{this._resolving=null},e=>this.destroy(e));
  }
  if(o.timeout)this.setTimeout(o.timeout);
  return this;
 }
 hostConnected(tls){
  this.connecting=false;this.pending=false;this._touch();
  if(tls){this.authorized=!this.authorizationError;this._tlsInfo=tls;this.emit('secureConnect')}
  else this.emit('connect');
  this.emit('ready');if(this._wantRead)this._read();else if(!this.destroyed&&!this.isPaused())this.read(0);
 }
 hostData(bytes){this.bytesRead+=bytes.byteLength;this._touch();this.push(Buffer.from(bytes.buffer,bytes.byteOffset,bytes.byteLength))}
 hostWritten(cb){const f=this._writes.get(cb);if(f){this._writes.delete(cb);this._touch();f()}}
 hostClosed(reason){this._id=null;this.connecting=false;this.pending=false;for(const cb of this._writes.values())cb(error(reason||'socket closed'));this._writes.clear();if(reason)this.destroy(error(reason));else{this.push(null);this.destroy()}}
 _read(){this._wantRead=true;if(this._id!==null)b.rpc('command',this._id,'resume')}
 _write(chunk,enc,cb){
  if(this._resolving){this._resolving.then(()=>this._write(chunk,enc,cb),cb);return}
  if(this._id===null){cb(error('socket not connected'));return}
  const id=b.nextId();
  this._writes.set(id,context.bind(cb));
  if(!b.write(this._id,id,chunk)){this._writes.delete(id);cb(error('EACCES: write rejected or queue full'));return}
  this.bytesWritten+=chunk.length;
 }
 _final(cb){
  if(this._resolving){this._resolving.then(()=>this._final(cb),cb);return}
  if(this._id!==null)b.rpc('command',this._id,'end');
  cb();
 }
 _destroy(err,cb){if(this._id!==null){const id=this._id;this._id=null;b.sockets.delete(id);b.rpc('command',id,'close')}if(this._timeout)timers.clearTimeout(this._timeout);for(const f of this._writes.values())f(err||error('socket destroyed'));this._writes.clear();cb(err)}
 _touch(){if(this._timeoutMs){if(this._timeout)timers.clearTimeout(this._timeout);this._timeout=timers.setTimeout(()=>this.emit('timeout'),this._timeoutMs)}}
 setTimeout(ms,cb){if(cb)this.once('timeout',cb);if(this._timeout)timers.clearTimeout(this._timeout);this._timeoutMs=ms;this._touch();return this}
 setNoDelay(){return this}setKeepAlive(){return this}ref(){return this}unref(){return this}destroySoon(){this.end();return this}
 address(){return {address:this.localAddress,port:this.localPort,family:this.localFamily}}
}
class Server extends EventEmitter{
 constructor(options,listener){
  super();
  if(typeof options==='function'){listener=options;options={}}
  this.options=options||{};
  this._id=null;
  this._address=null;
  this._connections=new Set();
  this.listening=false;
  if(listener)this.on('connection',listener);
 }
 listen(port=0,host,backlog,callback){
  if(this._id!==null)throw error('server already listening','ERR_SERVER_ALREADY_LISTEN');
  if(typeof backlog==='function')callback=backlog;
  if(typeof host==='function'){callback=host;host=undefined}
  if(typeof port==='function'){callback=port;port=0}
  const path=typeof port==='object'?port.path:typeof port==='string'&&!/^\d+$/.test(port)?port:undefined;
  if(typeof port==='object'){host=port.host;port=port.port}
  const endpoint=path!==undefined?b.rpc('unix_listen',path,true,!!this._tls)
   :b.rpc('server_listen',host||'127.0.0.1',portNumber(port),!!this._tls,true);
  this._id=endpoint.id;
  this._address=endpoint.path??{address:endpoint.address,family:endpoint.family,port:endpoint.port};
  this._scope=context.snapshot();
  this.listening=true;
  b.servers.set(this._id,this);
  if(callback)this.once('listening',callback);
  queueMicrotask(()=>{if(this.listening)this.emit('listening')});
  return this;
 }
 _socket(){return new Socket(this.options)}
 _accept(id,info){
  if(!this.listening || this._connections.size>=this.maxConnections ||
     (this.options.blockList && (!info.remoteAddress || !info.remoteFamily ||
      this.options.blockList.check(info.remoteAddress,info.remoteFamily)))){
   b.rpc('command',id,'close');
   this.emit('drop',info);
   return;
  }
  const socket=this._socket();
  Object.assign(socket,info,{server:this,_scope:this._scope,_id:id,pending:false});
  if(this._tls){socket._tlsInfo=info;socket.servername=info.servername??false}
  if(this.options.pauseOnConnect)socket.pause();
  b.sockets.set(id,socket);
  this._connections.add(socket);
  socket.once('close',()=>{this._connections.delete(socket);this._finishClose()});
  context.scope(this._scope,()=>{
   if(!this.emit(this._tls?'secureConnection':'connection',socket))socket.destroy();
   // Start a bounded read for a FIN even if the peer never sends data.
   if(!socket.destroyed&&!socket.isPaused())socket.read(0);
  },undefined,[]);
 }
 getConnections(callback){queueMicrotask(()=>callback(null,this._connections.size))}
 address(){return this._address}
 close(cb){
  if(this._id===null){if(cb)queueMicrotask(()=>cb(error('server is not running','ERR_SERVER_NOT_RUNNING')));return this}
  if(cb)this.once('close',cb);
  b.rpc('server_close',this._id);
  this.listening=false;
  return this;
 }
 _closed(){this.listening=false;this._address=null;this._id=null;this._finishClose()}
 _finishClose(){if(this._id===null&&!this._connections.size)this.emit('close')}
}
function createConnection(...args){return new Socket().connect(...args)}
module.exports={getDefaultAutoSelectFamily:()=>selectFamily,setDefaultAutoSelectFamily,
 getDefaultAutoSelectFamilyAttemptTimeout:()=>attemptTimeout,setDefaultAutoSelectFamilyAttemptTimeout,Socket,Stream:Socket,connect:createConnection,createConnection,...addresses,Server,createServer:(...args)=>new Server(...args)};

// Host-backed platform feature probe for the official common/net helper.
Object.defineProperty(module.exports,Symbol.for("cavetto.net.canBindLoopback"),{
 value:address=>b.rpc("can_bind_loopback",address)
});
