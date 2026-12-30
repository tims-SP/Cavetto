const {getCACertificates,setDefaultCACertificates,hasDefaultOverride}=require("./tls-ca.ts");
const peer=require("./tls-peer.ts");
const {X509Certificate,createHash,randomBytes}=require("./crypto.cjs");
const tlsContext=require("./tls-context.ts");
const tlsSni=require("./tls-sni.ts");
const fragment=require("./tls-fragment.ts");
const {Socket,Server:TcpServer}=require('./net.cjs'),b=require('./bridge.cjs'),context=require('./async-context.cjs');
const bound=require("./net-bound.ts");
// Only a live ClientHello callback can select the identity used by rustls.
const activeHellos=new WeakMap();
const offeredSessions=new WeakMap();
const clientIdentityChecks=new WeakMap();
// During a pending dial Node exposes the offered ticket. Keep only a bounded
// index of public ticket values. Only the host can decide to resume a session.
const sessionTickets=new Map();
// An upgrade uses the existing transport. Leave a live BoundSocket with
// its owner, but let Socket validate other handles as usual. Read each
// option on its original receiver only when Socket asks for it.
function upgradeOptions(options){
 return new Proxy(Object.create(null),{
  get(_,key){
   const value=options[key];
   return key==='handle'&&value instanceof bound.BoundSocket&&bound.reserved(value)?undefined:value;
  }
 });
}
class TLSSocket extends Socket{
 #session=null;
 #ticket;
 #hasCA;#rejectUnauthorized;#servername;
 #dialed = false;
 #ca;
 constructor(socket,settings){
  const wrap=socket instanceof Socket && settings?.isServer===true;
  const options=wrap ? settings : socket??settings??{};
  super(wrap?upgradeOptions(options):options);
  try{
   this.encrypted=true;
   this._trace=options.enableTrace===true;
   this.authorized=false;
   this.authorizationError=null;
   this.#ca = options.ca;
   this.#hasCA = this.#ca !== undefined || hasDefaultOverride();
   this.#rejectUnauthorized=options.rejectUnauthorized!==false;
   this.#servername=options.servername;
   this.servername=null;
   this.alpnProtocol=null;
   const protocols=(wrap||socket==null)?options.ALPNProtocols:undefined;
   if(protocols!=null){
    if(!Array.isArray(protocols)&&!ArrayBuffer.isView(protocols))throw TypeError('Must give a Buffer as first argument');
    if(Array.isArray(protocols))for(const entry of protocols){
     if(typeof entry!=='string')throw Object.assign(TypeError('Expected an ALPN protocol string'),{code:'ERR_INVALID_ARG_TYPE'});
    }
    this._alpnWire=require('./alpn.ts').alpnWire(protocols);
   }
   if(wrap)this.#wrapServer(socket,options);
  }catch(error){
   // Socket may already have adopted a reservation before TLS setup failed.
   try{bound.release(this)}catch{/* Preserve the original constructor error. */}
   throw error;
  }
 }
 #wrapServer(socket,options){
  const fail=(message,code)=>Object.assign(new Error(message),{code});
  if(socket.encrypted||socket.server==null||socket._id===null||socket.destroyed||socket._pipe)
   throw fail('TLS server requires an accepted raw socket','ERR_TLS_INVALID_STATE');
  if(options.requestCert)
   throw fail('TLS identity and trust policy are host supplied','EACCES');
  if(options.ALPNCallback!==undefined)
   throw Object.assign(TypeError('ALPN callbacks require a TLS listener'),{code:'ENOTSUP'});
  tlsContext.validate(options,true);
  if(options.secureContext!=null){
   const digest=tlsContext.contextIdentity(options.secureContext);
   if(!digest || !b.rpc('tls_identity',digest))throw fail('TLS identity must be installed by the host','EACCES');
  }else tlsContext.serverOptions(options,createHash);
  const id=socket._id;
  if(!b.rpc('tls_accept',id,this._alpnWire??null,this._trace)){
   throw fail('TLS handshake rejected','ERR_TLS_INVALID_STATE');
  }
  this._scope=socket._scope;
  this._adoptEndpoints(socket);
  this.server=socket.server;
  this._id=id;
  this.secureConnecting=true;
  socket._id=null;
  b.sockets.set(id,this);
  this.once('close',()=>socket.destroy());
  socket.once('close',()=>this.destroy());
 }
 setServername(name){
  if(typeof name!=='string')throw Object.assign(TypeError('The "name" argument must be of type string. Received '+require('./argument-errors.ts').received(name)),{code:'ERR_INVALID_ARG_TYPE'});
  if(this._tlsInfo?.server)throw Object.assign(Error('Cannot set servername on a server socket'),{code:'ERR_TLS_SNI_FROM_SERVER'});
  if(this.destroyed)throw new TypeError('Cannot set servername on a destroyed socket');
  this.#servername=name;
 }
 connect(...args) {
  // net.Socket permits reconnecting. A TLS socket belongs to one handshake.
  if (this.#dialed || this.destroyed || this.connecting || this._resolving || this._id !== null || this._tlsInfo) {
    throw Object.assign(new Error("Use a fresh TLS socket"), {code: "ENOTSUP"});
  }
  const {options, callback} = connectOptions(args);
  if(options.socket&&bound.reserved(this))
   bound.invalidValue("Cannot upgrade another socket with a bound TLS socket");
  const ca = options.ca ?? this.#ca;
  const rejectUnauthorized = options.rejectUnauthorized ?? this.#rejectUnauthorized;
  this.#dialed = true;
  this.#ca = undefined;
  this.#hasCA = ca !== undefined || hasDefaultOverride();
  this.#rejectUnauthorized = rejectUnauthorized !== false;
  if (callback) this.once("secureConnect", callback);
  return dial(this, {...options, ca, rejectUnauthorized}, this.#servername);
 }
 _read(){
  // Socket.hostConnected replays demand after the secureConnect listeners.
  if(this.connecting){this._wantRead=true;return}
  super._read();
 }
 enableTrace(){
  if(this.destroyed)return null;
  this._trace=true;
  if(this._id!==null)b.rpc('command',this._id,'tls_trace');
 }
 disableRenegotiation(){
  // The native provider never performs legacy renegotiation, so this is an
  // idempotent guarantee rather than a toggle.
 }
 renegotiate(options,callback){
  if(typeof options==='function'){callback=options;options=undefined}
  if(options===undefined||options===null||typeof options!=='object'||Array.isArray(options))
   throw Object.assign(TypeError('The "options" argument must be of type object. Received '+require('./argument-errors.ts').received(options)),{code:'ERR_INVALID_ARG_TYPE'});
  if(callback!==undefined&&typeof callback!=='function')
   throw Object.assign(TypeError('The "callback" argument must be of type function. Received '+require('./argument-errors.ts').received(callback)),{code:'ERR_INVALID_ARG_TYPE'});
  if(this.destroyed)return;
  // The native provider supports TLS 1.2 and 1.3 but never legacy
  // renegotiation, so a successful handshake cannot be emulated.
  const error=this.getProtocol()==='TLSv1.2'
   ?Object.assign(Error('Renegotiation is not supported'),{code:'ERR_TLS_RENEGOTIATION_UNSUPPORTED'})
   :Object.assign(Error('Renegotiation is not supported in TLS 1.3'),{code:'ERR_SSL_WRONG_SSL_VERSION'});
  if(callback)process.nextTick(callback,error);
  return false;
 }
 hostClosed(reason){
  if(this.connecting && !this._tlsInfo && /^(?:tls handshake eof|Connection reset by peer(?: \(os error \d+\))?)$/.test(reason)){
   // Like the TLS client in Node, surface EOF before reporting that the
   // transport closed without establishing a secure connection.
   this._id=null;
   this.connecting=false;
   this.once('end',()=>this.destroy(Object.assign(
    Error('Client network socket disconnected before secure TLS connection was established'),
    {code:'ECONNRESET'})));
   this.push(null);
   this.resume();
   return;
  }
  super.hostClosed(reason);
 }
 _cleanup(err,cb){
  const identity=clientIdentityChecks.get(this);
  clientIdentityChecks.delete(this);
  identity?.resolve();
  super._cleanup(err,cb);
 }
 hostConnected(info,local){
  const negotiated=info?.alpnProtocol;
  this.alpnProtocol=typeof negotiated==='string'&&negotiated!==""?negotiated:false;
  if(info?.server && this.secureConnecting){
   this.secureConnecting=false;
   this.servername=info.servername??false;
   this._tlsInfo=info;
   this.emit('secure');
   if(!this.destroyed&&!this.isPaused())this.read(0);
   return;
  }
  // Only a successful native chain and hostname check reaches this callback.
  // A self-signed leaf pinned by the host is not an application trust root.
  if(info?.localAlias){
   this.authorizationError='ERR_TLS_CERT_ALTNAME_INVALID';
  }else if(info?.selfSignedLeaf&&!this.#hasCA){
   this.authorizationError='DEPTH_ZERO_SELF_SIGNED_CERT';
   if(this.#rejectUnauthorized){
    this.connecting=false;
    this.destroy(Object.assign(Error('self-signed certificate'),{code:this.authorizationError}));
    return;
   }
  }
  const identity=clientIdentityChecks.get(this);
  let authorized=this.authorizationError===null;
  if(identity){
   const id=this._id;
   if(this.destroyed||id===null)return;
   if(authorized&&!info?.resumed){
    try{
     const err=identity.options.checkServerIdentity(identity.name,peer.legacyPeer(X509Certificate,info?.peer,true));
     if(this.destroyed||this._id!==id)return;
     if(err){
      authorized=false;
      this.authorizationError=err.code||err.message;
      if(this.#rejectUnauthorized){
       this.destroy(err);
       return;
      }
     }
    }catch(error){
     this.destroy(error);
     return;
    }
   }
   if(this.destroyed||this._id!==id)return;
   clientIdentityChecks.delete(this);
   if(this._resolving===identity.promise)this._resolving=null;
   identity.resolve();
  }
  if(!info?.resumed)this.#ticket=typeof info?.ticket==='string'?info.ticket:undefined;
  if(typeof info?.session==='string'){
   const copy=Buffer.from(info.session,'base64');
   if(copy.length===32)this.#session=copy;
  }
  this.secureConnecting=false;
  super.hostConnected(info,local,authorized);
 }
 getPeerCertificate(detailed=false){
  return this.destroyed?null:peer.legacyPeer(X509Certificate,this._tlsInfo?.peer,detailed);
 }
 getPeerX509Certificate(){
  if(!this.destroyed)return peer.peerX509(X509Certificate,this._tlsInfo?.peer);
 }
 getX509Certificate(){
  if(!this.destroyed && this._tlsInfo?.server){
   const leaf=this._tlsInfo.localLeaf??b.rpc("tls_local_certificate");
   if(leaf)return new X509Certificate(Buffer.from(leaf,"base64"));
  }
 }
 getCertificate(){return this.destroyed?null:(this.getX509Certificate()?.toLegacyObject()??{})}
 getCipher(){return this.destroyed?null:tlsContext.cipherInfo(this._tlsInfo?.cipher)}
 getSharedSigalgs(){return this.destroyed?null:(this._tlsInfo?.sharedSigalgs?.slice()??[])}
 getEphemeralKeyInfo(){
  if(this.destroyed||this._tlsInfo?.server)return null;
  return peer.ephemeralKey(this._tlsInfo?.group);
 }
 getProtocol(){return this.destroyed?null:(this._tlsInfo?.protocol??"TLSv1.3")}
 getFinished(){
  return this.destroyed?null:this._tlsInfo?.finished?Buffer.from(this._tlsInfo.finished,'base64'):undefined;
 }
 getPeerFinished(){
  return this.destroyed?null:this._tlsInfo?.peerFinished?Buffer.from(this._tlsInfo.peerFinished,'base64'):undefined;
 }
 getTLSTicket(){
  if(this.destroyed)return null;
  if(this.#ticket!==undefined)return Buffer.from(this.#ticket,'base64');
 }
 getSession(){
  if(this.destroyed)return null;
  return this.#session===null?undefined:Buffer.from(this.#session);
 }
 setSession(session){
  if(session===undefined)return;
  if(this.destroyed){
   if(typeof session==='string'||Buffer.isBuffer(session))return;
   throw TypeError("Cannot read properties of null (reading 'setSession')");
  }
  if(typeof session!=='string'&&!ArrayBuffer.isView(session))
   throw Object.assign(TypeError('Session must be a buffer'),{code:'ERR_INVALID_ARG_TYPE'});
  // A token is only an offer. The Rust store validates the destination and
  // trust policy before passing the corresponding session to rustls.
  offeredSessions.delete(this);
  if(typeof session==='string'?session.length!==32:session.byteLength!==32)return;
  const copy=typeof session==='string'?Buffer.from(session,'latin1'):
   Buffer.from(new Uint8Array(session.buffer,session.byteOffset,session.byteLength));
  const token=copy.toString('base64');
  offeredSessions.set(this,token);
  if(!this._tlsInfo)this.#ticket=sessionTickets.get(token);
 }
 _setHostSession([value,ticket]){
  if(typeof value!=='string')return;
  const copy=Buffer.from(value,'base64');
  if(copy.length!==32)return;
  this.#session=copy;
  if(typeof ticket==='string'){
   if(sessionTickets.size>=128)sessionTickets.delete(sessionTickets.keys().next().value);
   sessionTickets.set(value,ticket);
   if(!this.isSessionReused())this.#ticket=ticket;
  }
  // A resumed handshake can refresh rustls state without a new Node session event.
  if(!this.isSessionReused())this.emit('session',Buffer.from(copy));
 }

 isSessionReused(){return this._tlsInfo?.resumed===true}
 exportKeyingMaterial(length,label,context){
  const exportKeying=require('./tls-export.ts');
  const size=exportKeying.validateLength(length);
  const name=exportKeying.validateLabel(label);
  const data=exportKeying.validateContext(context);
  exportKeying.validateEstablished(this._tlsInfo,this._id);
  const out=b.rpc('tls_export',this._id,size,name,data===null?null:data.toString('base64'));
  if(typeof out!=='string')throw Object.assign(Error('TLS keying material unavailable'),{code:'ERR_TLS_INVALID_STATE'});
  return Buffer.from(out,'base64');
 }
 setKeyCert(options){
  if(this.destroyed)return;
  const digest=tlsSni.keyCertIdentity(options);
  const hello=activeHellos.get(this);
  if(!hello)throw Object.assign(Error('No pending TLS handshake'),{code:'ERR_TLS_INVALID_STATE'});
  hello.identity=digest;
 }
 setMaxSendFragment(size){
  if(typeof size!=='number'){
   throw Object.assign(TypeError('The "size" argument must be of type number. Received '+require('./argument-errors.ts').received(size)),{code:'ERR_INVALID_ARG_TYPE'});
  }
  if(!Number.isInteger(size)||size<-2147483648||size>2147483647){
   const expected=Number.isInteger(size)?'>= -2147483648 && <= 2147483647':'an integer';
   throw Object.assign(RangeError('The value of "size" is out of range. It must be '+expected+'. Received '+size),{code:'ERR_OUT_OF_RANGE'});
  }
  if(this.destroyed)throw new TypeError('Cannot set max send fragment on a destroyed socket');
  // The native provider only supports the documented 512..16384 range. An
  // unsupported size is rejected without disturbing the previous bound.
  if(size<512||size>16384)return false;
  fragment.setMaxSendFragment(this,size);
  return true;
 }
}
// Shared dial path for tls.connect() and TLSSocket#connect(). The optional
// override carries a servername set with setServername() before connecting.
function dial(s,o,override){
 s.secureConnecting=true;
 s._tlsVersion=tlsVersion(o);
 if(o.enableTrace===true)s._trace=true;
 if(o.session!==undefined)s.setSession(o.session);
 const sessionToken=offeredSessions.get(s)??null;
 offeredSessions.delete(s);
 let protocols=null;
 if(o.socket ? o.ca===undefined : o.path===undefined){
  protocols=o.ALPNProtocols===undefined ? s._alpnWire??null : require('./alpn.ts').alpnWire(o.ALPNProtocols);
 }
 try{
  // Verification is mandatory. A request for a permissive policy still uses
  // the same host-controlled trust store and hostname checks as every dial.
  const name=override||o.servername||o.host||o.socket?.remoteAddress||'localhost';
  if(typeof o.checkServerIdentity==='function'){
   // Defer both writes and FIN until the host and the application agree.
   // Socket's one pending write owns the callback, including on teardown.
   const {promise,resolve}=Promise.withResolvers();
   clientIdentityChecks.set(s,{name,options:o,promise,resolve});
   s._resolving=promise;
  }
  if(o.ca!==undefined){
   if(o.socket)throw Object.assign(Error('Custom CA for upgraded sockets unsupported'),{code:'ENOTSUP'});
   const list=Array.isArray(o.ca)?o.ca:[o.ca];
   const ca=list.map(cert=>{
    if(typeof cert==='string')return cert;
    if(Buffer.isBuffer(cert)||cert instanceof Uint8Array)return Buffer.from(cert).toString('utf8');
    throw Object.assign(TypeError('Invalid CA certificate'),{code:'ERR_INVALID_ARG_TYPE'});
   }).join('\n');
   if(!ca.trim()||ca.length>256*1024)throw Object.assign(Error('Invalid CA bundle'),{code:'ERR_INVALID_ARG_VALUE'});
   return s._connect(o,name,ca,protocols,sessionToken);
  }
  if(!o.socket)return s._connect(o,name,undefined,protocols,sessionToken);
  const old=o.socket;
  const invalid=()=>Object.assign(Error('TLS upgrade requires a live TCP socket'),{code:'ERR_TLS_INVALID_STATE'});
  if(!(old instanceof Socket)||old.encrypted||old.destroyed||old._pipe)throw invalid();
  s._scope=context.snapshot();
  s.connecting=true;
  const pending=()=>old.writableLength>0||old._writes.size>0;
  const upgrade=id=>{
   s._adoptEndpoints(old);
   if(id==null||id!==old._id||old.destroyed||old.writableEnded||s.destroyed||
      b.sockets.get(id)!==old||pending())throw invalid();
   // Until the bounded native queue accepts the handshake, all events
   // (including close) still belong to the original TCP socket.
   if(!b.rpc('command',id,'upgrade',name,protocols))throw Error('TLS upgrade rejected');
   s._id=id;
   old._id=null;
   b.sockets.set(id,s);
   s.once('close',()=>{if(old._id===null&&!old.connecting&&!old.destroyed)old.destroy()});
  };
  if(!old.connecting&&!pending())upgrade(old._id);
  else{
   // A lookup or a connection race may not have selected a socket yet.
   // Hold writes behind the dial, preserving any identity-check barrier.
   const ready=Promise.withResolvers();
   s._resolving??=ready.promise;
   const cleanup=()=>{
    old.removeListener('connect',connected);
    old.removeListener('error',failed);
    old.removeListener('close',closed);
    s.removeListener('close',cleanup);
   };
   const failed=err=>{cleanup();s.destroy(err);ready.resolve()};
   const closed=()=>failed(invalid());
   const connected=()=>{
    const id=old._id;
    const handoff=err=>{
     if(err){
      // Writable fails buffered callbacks before scheduling its error
      // and close. Keep their one-shot listeners until that notification.
      s.removeListener('close',cleanup);
      s.destroy(err);
      ready.resolve();
      return;
     }
     cleanup();
     if(s.destroyed){ready.resolve();return}
     try{upgrade(id)}catch(error){failed(error);return}
     if(s._resolving===ready.promise)s._resolving=null;
     ready.resolve();
    };
    // Writable serializes the zero-length write after every queued slice.
    // No bytes are sent, and ACKs still belong to the TCP writer until then.
    if(!pending()||old.writableEnded){handoff();return}
    try{old.write(Buffer.alloc(0),handoff)}catch(err){failed(err)}
   };
   old.once('error',failed);
   old.once('close',closed);
   s.once('close',cleanup);
   if(old.connecting)old.once('connect',connected);
   else connected();
  }
 }catch(e){queueMicrotask(()=>s.destroy(e))}
 return s;
}
function connectOptions(args) {
 const callback = typeof args.at(-1) === "function" ? args.pop() : undefined;
 const port = args.shift();
 const host = typeof args[0] === "string" ? args.shift() : undefined;
 const options = tlsContext.clientOptions(typeof port === "object" ? {...port} : {port, host, ...args[0]});
 return {options, callback};
}
function connect(...args) {
 const {options, callback} = connectOptions(args);
 const socket = new TLSSocket(options.socket ? upgradeOptions(options) : options);
 try{
  if (callback) socket.once("secureConnect", callback);
  return dial(socket, options);
 }catch(err){
  // Only the new TLS wrapper owns the factory's reservation.
  try{bound.release(socket)}catch{}
  throw err;
 }
}
function tlsVersion(options){
 const method=options?.secureProtocol;
 if(options?.maxVersion==='TLSv1.2'||/^TLSv1_2(_client|_server)?_method$/.test(method))return 'TLSv1.2';
 if(options?.minVersion==='TLSv1.3'||/^TLSv1_3(_client|_server)?_method$/.test(method))return 'TLSv1.3';
 return null;
}
function copyTicketKeys(keys){
 if(!ArrayBuffer.isView(keys))throw Object.assign(TypeError('The "buffer" argument must be an instance of Buffer, TypedArray, or DataView. Received '+require('./argument-errors.ts').received(keys)),{code:'ERR_INVALID_ARG_TYPE'});
 if(keys.byteLength!==48)throw Object.assign(Error('Session ticket keys must be a 48-byte buffer'),{code:'ERR_INTERNAL_ASSERTION'});
 return Buffer.from(new Uint8Array(keys.buffer,keys.byteOffset,keys.byteLength));
}
function rawTransport(socket){
 return socket._tlsTransport&&socket._id===null&&!socket.connecting&&!socket._resolving&&!socket.destroyed;
}
class Server extends TcpServer{
 #ticketKeys;
 constructor(options,listener){
  if(typeof options==='function'){listener=options;options={}}
  const protocols=tlsContext.validate(options??{},true);
  const initialTicketKeys=!options?.ticketKeys
   ?randomBytes(48)
   :copyTicketKeys(options.ticketKeys);
  options=tlsContext.serverOptions(options,createHash);
  if(options?.requestCert){
   throw Object.assign(Error('TLS identity and trust policy are host supplied'),{code:'EACCES'});
  }
  super(options);
  this.#ticketKeys=initialTicketKeys;
  const {ALPNProtocols,ALPNCallback}=options??{};
  if(ALPNCallback!==undefined){
   if(typeof ALPNCallback!=='function')throw Object.assign(TypeError('Expected an ALPN callback'),{code:'ERR_INVALID_ARG_TYPE'});
   if(ALPNProtocols!==undefined)throw Object.assign(TypeError('Conflicting ALPN options'),{code:'ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS'});
  }
  this._tls=true;
  this._tlsVersion=tlsVersion(options);
  this._alpnProtocols=protocols;
  this._alpnCallback=ALPNCallback;
  this._trace=options?.enableTrace===true;
  if(listener)this.on('secureConnection',listener);
 }
 #raw=new Map();
 #hello=new Map();
 _rawConnection(info){
  const {remoteAddress,remoteFamily,rawToken,server}=info;
  let raw,installed=false,failed=false;
  const current=()=>rawTransport(raw)&&this.#raw.get(rawToken)===raw&&
   this._id===server&&b.servers.get(server)===this;
  try{
   const list=this.options.blockList;
   if(this._connections.size>=this.maxConnections ||
      (list&&(!remoteAddress||!remoteFamily||list.check(remoteAddress,remoteFamily)))){
    this.emit('drop',info);
    return;
   }
   raw=new Socket();
   this.#raw.set(rawToken,raw);
   raw._adoptEndpoints(info);
   Object.assign(raw,{server:this,_scope:this._scope,_tlsTransport:true});
   if(this.options.pauseOnConnect)raw.pause();
   raw.once('close',()=>{
    try{
     if(this.#raw.get(rawToken)!==raw)return;
     this.#raw.delete(rawToken);
     b.rpc('tls_raw',rawToken,false);
    }finally{raw._tlsTransport=false}
   });
   if(!current())return;
   // Listener exceptions do not revoke an installed raw connection.
   // An explicit destroy during the callback still denies the handshake.
   installed=true;
   context.scope(raw._scope,()=>this.emit('connection',raw),undefined,[]);
  }catch(error){
   failed=true;
   throw error;
  }finally{
   try{
    const allow=installed&&current();
    const accepted=b.rpc('tls_raw',rawToken,allow);
    if(raw&&(!accepted||!allow))this._rawClosed(rawToken,raw);
   }catch(error){
    try{b.rpc('tls_raw',rawToken,false)}catch{}
    if(raw)try{this._rawClosed(rawToken,raw)}catch{}
    if(!failed)throw error;
   }
  }
 }
 // Capture both identities before net.Server runs any admission hooks.
 // Keep the maps and write barrier intact until its final ownership check.
 _acceptTLS(info){
  const helloToken=Object.hasOwn(info,'helloToken')?info.helloToken:undefined;
  const rawToken=Object.hasOwn(info,'rawToken')?info.rawToken:undefined;
  const pending=helloToken===undefined?undefined:this.#hello.get(helloToken);
  const raw=rawToken===undefined?undefined:this.#raw.get(rawToken);
  let attached=false,secure,id;
  const closeSecure=()=>{
   if(!attached)return;
   attached=false;
   if(secure._id===id&&b.sockets.get(id)===secure)secure.destroy();
  };
  const closeRaw=()=>{
   if(!attached)return;
   attached=false;
   if(rawTransport(raw))raw.destroy();
  };
  return {
   socket:pending?.socket,
   promise:pending?.promise,
   valid:()=>(helloToken===undefined||pending&&this.#hello.get(helloToken)===pending)&&
    (rawToken===undefined||raw&&rawTransport(raw)&&this.#raw.get(rawToken)===raw),
   attach:(socket,handle)=>{
    if(!raw)return;
    // rustls owns the TCP stream. Only tie the two close lifetimes.
    secure=socket;
    id=handle;
    raw.once('close',closeSecure);
    secure.once('close',closeRaw);
   },
   commit:()=>{
    if(pending){
     // Avoid running a replacement setter between the last ownership
     // check and resolving writes queued in the ALPN callback.
     if(Object.getOwnPropertyDescriptor(pending.socket,'_resolving')?.value!==pending.promise)return false;
     Object.defineProperty(pending.socket,'_resolving',{value:null});
     this.#hello.delete(helloToken);
    }
    if(raw)this.#raw.delete(rawToken);
    attached=true;
    pending?.resolve();
    return true;
   },
   rollback:clean=>{
    attached=false;
    if(secure){
     clean(()=>raw.removeListener('close',closeSecure));
     clean(()=>secure.removeListener('close',closeRaw));
    }
    if(pending)clean(()=>this._tlsHelloFailed(helloToken,pending));
    if(raw)clean(()=>this._rawClosed(rawToken,raw));
   },
  };
 }
 _rawClosed(token,raw=this.#raw.get(token)){
  if(!raw||this.#raw.get(token)!==raw)return;
  this.#raw.delete(token);
  if(raw._id===null&&!raw.connecting&&!raw._resolving&&!raw.destroyed)raw.destroy();
 }
 _tlsHello({token,servername,protocols}){
  let pending,replied=false;
  try{
   const listener=this._id,scope=this._scope;
   const socket=this._socket();
   // Keep writes behind the same barrier until _accept installs the id.
   const {promise,resolve,reject}=Promise.withResolvers();
   promise.catch(()=>{});
   pending={socket,promise,resolve,reject};
   this.#hello.set(token,pending);
   socket._resolving=promise;
   socket.server=this;
   socket.servername=servername??false;
   socket._scope=scope;
   const hello={identity:null};
   activeHellos.set(socket,hello);
   let selected;
   try{
    selected=context.scope(scope,this._alpnCallback,socket,[{servername,protocols:protocols.slice()}]);
   }finally{
    if(activeHellos.get(socket)===hello)activeHellos.delete(socket);
   }
   const index=protocols.indexOf(selected);
   if(index<0&&selected!==undefined)
    throw Object.assign(TypeError('The ALPN callback returned an invalid protocol'),{code:'ERR_TLS_ALPN_CALLBACK_INVALID_RESULT'});
   const denied=index<0||socket.destroyed||socket._resolving!==promise||socket.connecting||socket._id!==null||
    this.#hello.get(token)!==pending||this._id!==listener||b.servers.get(listener)!==this;
   const accepted=b.rpc('tls_hello_reply',token,denied?-1:index,hello.identity);
   replied=true;
   if(!accepted||denied)this._tlsHelloFailed(token,pending);
  }catch(error){
   if(!replied)try{b.rpc('tls_hello_reply',token,-1,null)}catch{}
   if(pending)try{this._tlsHelloFailed(token,pending)}catch{}
   throw error;
  }
 }
 _closed(){
  // Cleanup can call application hooks. Drain both original token sets
  // and retire the native listener even if one of those hooks throws.
  const raw=[...this.#raw],hello=[...this.#hello];
  let failure;
  const clean=fn=>{try{fn()}catch(error){failure??={error}}};
  for(const [token,socket] of raw)clean(()=>this._rawClosed(token,socket));
  for(const [token,pending] of hello)clean(()=>this._tlsHelloFailed(token,pending));
  clean(()=>super._closed());
  if(failure)throw failure.error;
 }
 _tlsHelloFailed(token,pending=this.#hello.get(token)){
  if(!pending)return;
  // Settle the captured promise even if a getter, a destroy hook or a
  // replacement map entry prevents us from touching the socket itself.
  pending.reject(Object.assign(Error('TLS handshake failed'),{code:'ERR_TLS_HANDSHAKE_FAILED'}));
  if(this.#hello.get(token)!==pending)return;
  this.#hello.delete(token);
  const {socket,promise}=pending;
  if(socket._id===null&&!socket.connecting&&socket._resolving===promise){
   socket._resolving=null;
   if(!socket.destroyed)socket.destroy();
  }
 }
 addContext(servername,context){
  return tlsSni.addContext(this,servername,context);
 }
 setSecureContext(options){
  return tlsSni.setSecureContext(this,options);
 }
 getTicketKeys(){
  return Buffer.from(this.#ticketKeys);
 }
 setTicketKeys(keys){
  const copy=copyTicketKeys(keys);
  if(this._listening && this._id!==null && typeof this._address!=="string"){
   if(!b.rpc("tls_ticket_keys",this._id,copy.toString("base64")))throw Object.assign(Error('Session ticket keys update rejected'),{code:'ERR_TLS_INVALID_STATE'});
  }
  this.#ticketKeys=copy;
 }
 listen(...args){
  const result=super.listen(...args);
  if(this._id!==null)tlsSni.syncContexts(this);
  return result;
 }
 _socket(){return new TLSSocket(this.options)}
}
module.exports={
 ...tlsContext.inventory(b.rpc("tls_capabilities")),
 checkServerIdentity:require("./tls-identity.ts").checkServerIdentity,
 convertALPNProtocols:require('./alpn.ts').convertALPNProtocols,
 connect,TLSSocket,Server,createServer:(...args)=>new Server(...args),
 SecureContext:tlsContext.SecureContext,createSecureContext:tlsContext.createSecureContext,
 getCACertificates,setDefaultCACertificates,
 get rootCertificates(){return getCACertificates("bundled")},
};
