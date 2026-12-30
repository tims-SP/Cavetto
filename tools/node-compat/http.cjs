// HTTP/1.1 client semantics on the scoped TCP/TLS provider. The
// separate native listener uses Hyper; no redirect policy or proxy bypass.
const {Writable,finished}=require('stream'),{Buffer}=require('buffer');
const dc=require('./diagnostics.ts');
const onClientRequestCreatedChannel=dc.channel('http.client.request.created');
const onClientRequestStartChannel=dc.channel('http.client.request.start');
const onClientRequestErrorChannel=dc.channel('http.client.request.error');
const onClientResponseFinishChannel=dc.channel('http.client.response.finish');
const context=require('./async-context.cjs');
const fetchTiming=require('./fetch-timing.ts');
const {route,validateEnv,proxyConfig}=require('./http-proxy.ts');
const {rpc}=require('./bridge.cjs');
const {HTTPParser}=require('http-parser-js');
const {IncomingMessage:UpstreamIncomingMessage}=require('./vendor/gjsify-http/incoming-message.ts');
const {STATUS_CODES,METHODS,maxHeaderSize,validateHeaderName,validateHeaderValue,
 isValidHeaderName,isValidHeaderValue,distinct,joined,trailers}=require('./http-headers.ts');
const net=require('./net.cjs'),tls=require('./tls.cjs'),dns=require('./dns.cjs');
const {URL}=require('whatwg-url');
// The pool belongs to this bootstrap, never to the process or another app.
let maxIdleParsers=1000;
const idleParsers=[];
function setMaxIdleHTTPParsers(max){
 if(typeof max!=='number')throw Object.assign(TypeError('max must be a number'),{code:'ERR_INVALID_ARG_TYPE'});
 if(!Number.isSafeInteger(max)||max<1)throw Object.assign(RangeError('max must be a positive safe integer'),{code:'ERR_OUT_OF_RANGE'});
 maxIdleParsers=max;
 if(idleParsers.length>max)idleParsers.length=max;
}
function acquireParser(){
 const parser=idleParsers.pop()||new HTTPParser();
 parser.initialize(HTTPParser.RESPONSE);
 parser.maxHeaderSize=maxHeaderSize;
 return parser;
}
function releaseParser(parser){
 if(idleParsers.length>=maxIdleParsers)return;
 // Drop callback closures, any unfinished headers and input buffers before reuse.
 for(const key of Object.keys(parser))delete parser[key];
 idleParsers.push(parser);
}
const MAX_BODY=8*1024*1024;
const error=(code,message)=>Object.assign(Error(message),{code});
class IncomingMessage extends UpstreamIncomingMessage {
  constructor(socket){
    super();
    this.socket=socket;
    if(socket?.readableHighWaterMark!==undefined)this._readableState.highWaterMark=socket.readableHighWaterMark;
    this.rawTrailers=[];
    this.joinDuplicateHeaders=false;
    delete this.headers;
  }
  get connection(){return this.socket}
  set connection(socket){this.socket=socket}
  get headers(){return this._headers??=joined(this.rawHeaders,this.joinDuplicateHeaders)}
  set headers(value){this._headers=value}
  get headersDistinct(){return this._distinct??=distinct(this.rawHeaders)}
  set headersDistinct(value){this._distinct=value}
  get trailers(){return this._trailers??=joined(this.rawTrailers,this.joinDuplicateHeaders)}
  set trailers(value){this._trailers=value}
  get trailersDistinct(){return this._distinctTrailers??=distinct(this.rawTrailers)}
  set trailersDistinct(value){this._distinctTrailers=value}
  _receiveTrailers(raw){
    this.rawTrailers=raw;
    this._trailers=this._distinctTrailers=undefined;
  }
  get signal(){
    if(!this._abortController){
      this._abortController=new AbortController();
      if(this.aborted)this._abortController.abort();
      else this.once('aborted',()=>this._abortController.abort());
    }
    return this._abortController.signal;
  }
  setTimeout(ms,cb){
    if(this.httpVersionMajor===2||!this.socket?.setTimeout)return super.setTimeout(ms,cb);
    if(cb)this.on('timeout',cb);
    this.socket.setTimeout(ms);
    return this;
  }
  push(chunk,encoding){
    // Hyper streams request bodies straight to IncomingMessage. No net
    // 'data' event runs for those chunks to refresh the socket deadline.
    if(this.socket?._httpMessage?.req===this)this.socket._touch?.();
    return super.push(chunk,encoding);
  }
  _read(){this.socket?.resume()}
  destroy(e){
    const done=this.complete&&(this.req?.res!==this||this.readableEnded);
    if(!done&&!this.destroyed&&!this.aborted){this.aborted=true;this.emit('aborted')}
    const result=super.destroy(e);
    if(done)this.aborted=false;
    return result;
  }
  _destroy(err,cb){
    if(this.req?.res!==this)return super._destroy(err,cb);
    // Parsing can finish while the response is still buffered. Destroying
    // an unread response aborts its socket, never a subsequent owner's.
    this.aborted=!this.complete||!this.readableEnded;
    if(!this.aborted&&!err)return cb();
    // Node lets listeners installed just after destroy() observe the error.
    // An unobserved response error must not become an uncaught exception.
    const finish=cause=>process.nextTick(()=>cb(this.listenerCount('error')?cause||err:null));
    const socket=this.socket;
    if(this.aborted&&socket&&!socket.destroyed&&socket._httpMessage===this.req){
      const cleanup=finished(socket,cause=>{
        cleanup();
        finish(cause?.code==='ERR_STREAM_PREMATURE_CLOSE'?null:cause);
      });
      socket.destroy(err);
    }else finish();
  }
}
const {Agent}=require('./http-agent.cjs');
const globalAgent=new Agent({keepAlive:true,scheduling:'lifo',timeout:5000});
function setGlobalProxyFromEnv(env=process.env){
 validateEnv(env);
 const httpProxy=proxyConfig(env,'http:',true);
 const httpsProxy=proxyConfig(env,'https:',true);
 if(!httpProxy&&!httpsProxy)return ()=>{};
 const https=require('./https.cjs');
 const httpAgent=module.exports.globalAgent,httpsAgent=https.globalAgent;
 const options={keepAlive:true,scheduling:'lifo',timeout:5000,proxyEnv:env};
 const nextHttp=httpProxy&&new Agent({...options});
 const nextHttps=httpsProxy&&new https.Agent({...options});
 if(nextHttp)module.exports.globalAgent=nextHttp;
 if(nextHttps)https.globalAgent=nextHttps;
 return ()=>{
  if(nextHttp)module.exports.globalAgent=httpAgent;
  if(nextHttps)https.globalAgent=httpsAgent;
 };
}
function parseOptions(input,options,protocol){
 let o={};
 if(typeof input==='string'||input instanceof URL){const u=new URL(input);o={protocol:u.protocol,hostname:u.hostname,port:u.port,path:u.pathname+u.search,auth:u.username?decodeURIComponent(u.username)+':'+decodeURIComponent(u.password):undefined};}
 else if(input&&typeof input==='object')o={...input};
 o={...o,...options};o.protocol=o.protocol||protocol;
 if(o.protocol!==protocol)throw error('ERR_INVALID_PROTOCOL','Protocol mismatch');
 fetchTiming.normalized(input,o);
 return o;
}
const {validationFlags,checkField}=require('./http-validation.ts');
const {kOutHeaders}=require('./http-symbols.ts');
function checkOutgoingFields(message,name,value,snapshot=false){
  // Only the top-level undefined is invalid. Sparse slots and undefined
  // elements are allowed, but each field still needs its own validation.
  if(value===undefined)validateHeaderValue(name,value);
  let fields=value;
  if(!Array.isArray(value))fields=[value];
  else if(snapshot)fields=Array.prototype.slice.call(value);
  for(const field of fields)checkField(message._validation,name,typeof field==='symbol'?field:String(field));
  return fields;
}
class OutgoingMessage extends Writable {
 get [kOutHeaders](){
  return Object.assign(Object.create(null),Object.fromEntries([...this.headers].map(([key,{name,value}])=>[key,[name,value]])));
 }
 set [kOutHeaders](fields){
  if(this.headersSent||this._header)throw error('ERR_HTTP_HEADERS_SENT','Cannot set headers after they are sent to the client');
  const previous=this.headers;
  this.headers=new Map();
  try{
   for(const [name,value] of Object.values(fields??{}))this.setHeader(name,value);
  }catch(err){
   this.headers=previous;
   throw err;
  }
 }
 _renderHeaders(){
  if(this._header||this.headersSent)throw error('ERR_HTTP_HEADERS_SENT','Cannot render headers after they are sent to the client');
  return Object.fromEntries([...this.headers.values()].map(({name,value})=>[name,value]));
 }
 constructor(autoDestroy=false,emitClose=true,highWaterMark=undefined){super({autoDestroy:autoDestroy===true,emitClose,highWaterMark});this.headers=new Map();this.headersSent=false;this.socket=null;this._trailers=[];this._validation=0;}
 get socket(){return this._socket}
 set socket(value){this._socket=value}
 get connection(){return this.socket}
 set connection(value){this.socket=value}
 get headersSent(){return !!this._sent}
 set headersSent(value){this._sent=value}
 setTimeout(ms,cb){
   if(cb)this.on('timeout',cb);
   if(this.socket)this.socket.setTimeout(ms);
   else this.once('socket',socket=>socket.setTimeout(ms));
   return this;
 }
 appendHeader(name,value){
   if(this.headersSent||this._header)throw error('ERR_HTTP_HEADERS_SENT','Cannot append headers after they are sent to the client');
   validateHeaderName(name);
   // Take a snapshot before mutating an existing array, including when
   // the caller appends the result of getHeader() back to itself.
   const values=checkOutgoingFields(this,name,value,true);
   const entry=this.headers.get(name.toLowerCase());
   if(!entry)return this.setHeader(name,value);
   if(!Array.isArray(entry.value))entry.value=[entry.value];
   for(const field of values)entry.value.push(field);
   return this;
 }
 setHeaders(fields){
   if(this.headersSent)throw error('ERR_HTTP_HEADERS_SENT','headers already sent');
   if(!(fields instanceof Map || fields instanceof Headers))throw Object.assign(TypeError('Expected Headers or Map'),{code:'ERR_INVALID_ARG_TYPE'});
   let cookies=null;
   for(const [key,value] of fields){
     if(key==='set-cookie'){
       cookies??=[];
       if(Array.isArray(value))cookies.push(...value);
       else cookies.push(value);
     }else this.setHeader(key,value);
   }
   if(cookies!==null){
     const raw=fields.raw?.()||{};
     const values=fields.getSetCookie?.()??raw[Object.keys(raw).find(k=>k.toLowerCase()==='set-cookie')]??cookies;
     this.setHeader('set-cookie',values);
   }
   return this;
 }
 addTrailers(fields){this._trailers=trailers(fields)}
 end(chunk,enc,cb){
   // Writable would otherwise report ERR_STREAM_DESTROYED on a subsequent
   // end(), losing the transport's original write error.
   if(this.errored){
     const callback=typeof chunk==='function'?chunk:typeof enc==='function'?enc:cb;
     if(callback)process.nextTick(callback,this.errored);
     return this;
   }
   return super.end(chunk,enc,cb);
 }
 _implicitHeader(){throw error('ERR_METHOD_NOT_IMPLEMENTED','The _implicitHeader() method is not implemented')}
 flushHeaders(){if(!this.headersSent)this._implicitHeader()}
 write(chunk,enc,cb){
   if(chunk===null)throw Object.assign(TypeError('May not write null values to stream'),{code:'ERR_STREAM_NULL_VALUES'});
   if(typeof chunk!=='string'&&!(chunk instanceof Uint8Array)){
     throw Object.assign(TypeError('The "chunk" argument must be of type string or an instance of Buffer or Uint8Array. Received '+require('./argument-errors.ts').received(chunk)),{code:'ERR_INVALID_ARG_TYPE'});
   }
   if(this._implicitHeader===OutgoingMessage.prototype._implicitHeader&&!this.headersSent)this._implicitHeader();
   return super.write(chunk,enc,cb);
 }
 setHeader(name,value){
   if(this.headersSent||this._header)throw error('ERR_HTTP_HEADERS_SENT','Cannot set headers after they are sent to the client');
   validateHeaderName(name);
   checkOutgoingFields(this,name,value);
   this.headers.set(name.toLowerCase(),{name,value});
   return this;
 }
 getHeader(k){return this.headers.get(String(k).toLowerCase())?.value}
 getHeaders(){return Object.assign(Object.create(null),Object.fromEntries([...this.headers].map(([k,v])=>[k,v.value])))}
 getHeaderNames(){return Object.keys(Object.fromEntries(this.headers))}
 getRawHeaderNames(){return this.getHeaderNames().map(k=>this.headers.get(k).name)}
 hasHeader(k){return this.headers.has(String(k).toLowerCase())}
 removeHeader(k){if(this.headersSent)throw error('ERR_HTTP_HEADERS_SENT','headers already sent');this.headers.delete(String(k).toLowerCase())}
 _write(chunk,enc,cb){
   if(!this.socket){this.once('socket',()=>this._write(chunk,enc,cb));return}
   if (!this.socket?.writable) return cb(error('ERR_SOCKET_CLOSED','No writable socket'));
   if (!this.headersSent) { this._implicitHeader(); this.headersSent=true; }
   this.socket.write(chunk,enc,cb);
 }
 _final(cb){
   if (!this.socket?.writable) return cb(error('ERR_SOCKET_CLOSED','No writable socket'));
   this.socket.write(Buffer.alloc(0),cb);
 }
}
class ClientRequest extends OutgoingMessage {
 #fetchTiming;
 #closeEmitted=false;
 #socketClosePending=false;
 #requestError;
 #errorEmitted=false;
 #emitRequestError(){
  if(!this.#requestError||this.#errorEmitted)return;
  this.#errorEmitted=true;
  this.emit('error',this.#requestError);
 }
 #emitClose(){
  if(this.#closeEmitted)return;
  this.#closeEmitted=true;
  this.#fetchTiming?.finish();
  this.destroyed=true;
  this.emit('close');
 }
 #highWaterMark;
 get finished(){return this.writableEnded}
 constructor(o,callback){
  if(typeof o==='string'||o instanceof URL)o=parseOptions(o,undefined,'http:');
  o??={};
  const highWaterMark=o.highWaterMark??undefined;
  super(false,false,highWaterMark);
  this.#highWaterMark=highWaterMark;
  this.#fetchTiming=fetchTiming.take(o);
  this._validation=validationFlags(o);
  for (const key of ['hostname','host']) {
   const value=o[key];
   if(value!=null&&typeof value!=='string'){
    const received=typeof value==='object'&&value.constructor?.name?'an instance of '+value.constructor.name:
      'type '+typeof value+' ('+require('util').inspect(value)+')';
    throw Object.assign(new TypeError('The "options.'+key+'" property must be of type string or one of undefined or null. Received '+received),{code:'ERR_INVALID_ARG_TYPE'});
   }
  }
  this.method=String(o.method||'GET').toUpperCase();validateHeaderName(this.method);
  this.path=o.path||'/';if(!this.path.startsWith('/')||/[^\x21-\x7e]/.test(this.path))throw error('ERR_UNESCAPED_CHARACTERS','invalid request target');
  this.protocol=o.protocol||'http:';this.host=o.hostname||o.host||'localhost';this.host=this.host.replace(/^\[|\]$/g,'');
  this.port=Number(o.port||(this.protocol==='https:'?443:80));if(!Number.isInteger(this.port)||this.port<=0||this.port>65535)throw error('ERR_SOCKET_BAD_PORT','invalid port');
  this.options=o;this.agent=o.agent===false?null:o.agent||(this.protocol==='https:'?require('./https.cjs'):module.exports).globalAgent;
  if(this.agent?.protocol&&this.agent.protocol!==this.protocol){
    throw Object.assign(TypeError('Protocol "'+this.protocol+'" not supported. Expected "'+this.agent.protocol+'"'),{code:'ERR_INVALID_PROTOCOL'});
  }
  this.reusedSocket=false;this.chunks=[];this.length=0;this.headersSent=false;this.aborted=false;this.socket=null;this.res=null;this.timeoutMs=o.timeout||0;
  if(o.socketPath!==undefined&&typeof o.socketPath!=='string')throw error('ERR_INVALID_ARG_TYPE','Invalid socket path');
  if(Array.isArray(o.headers)){
    const list=o.headers;
    if(!Array.isArray(list[0])&&list.length%2)throw error('ERR_INVALID_ARG_VALUE','Odd number of header elements');
    const pairs=Array.isArray(list[0])?list:Array.from({length:list.length/2},(_,i)=>[list[i*2],list[i*2+1]]);
    const cookies=[];
    let offset=0;
    for(const [k,v] of pairs){
      this.setHeader(k,this.hasHeader(k)?[].concat(this.getHeader(k),v):v);
      if(k.toLowerCase()==='cookie'){
        cookies.push({name:k,offset});
        offset+=Array.isArray(v)?v.length:1;
      }
    }
    // Keep raw Cookie rows separate. setHeader replaces the record (and
    // therefore these row boundaries) when the caller edits the field.
    if(cookies.length>1)this.headers.get('cookie').cookies=cookies;
  }else if(o.headers)for(const [k,v] of Object.entries(o.headers))this.setHeader(k,v);
  if(!Array.isArray(o.headers)&&o.auth&&!this.hasHeader('authorization'))this.setHeader('Authorization','Basic '+Buffer.from(o.auth).toString('base64'));
   if(this.options.setDefaultHeaders!==false&&this.options.setHost!==false&&!Array.isArray(this.options.headers)&&!this.hasHeader('host')){const host=this.host.includes(':')?'['+this.host+']':(this.options.hostname||this.options.host||'localhost');this.setHeader('Host',host+((this.protocol==='https:'?443:80)===this.port?'':':'+this.port))}

  if(callback)this.once('response',callback);
  const signal=o.signal;
  if(signal!==undefined){
   if(!signal||typeof signal.aborted!=='boolean'||typeof signal.addEventListener!=='function'||typeof signal.removeEventListener!=='function')
    throw Object.assign(TypeError('Expected an AbortSignal'),{code:'ERR_INVALID_ARG_TYPE'});
   const onAbort=()=>this.destroy(require('./events.ts').abortError(signal));
   if(signal.aborted)onAbort();
   else{
    const detach=require('./abort.ts').resistAbort(signal,onAbort);
    this.once('close',detach);
    if(signal.aborted)onAbort();
   }
  }
  this.on(require('events').errorMonitor,error=>{
   if(onClientRequestErrorChannel.hasSubscribers)onClientRequestErrorChannel.publish({request:this,error});
  });
  if(onClientRequestCreatedChannel.hasSubscribers)onClientRequestCreatedChannel.publish({request:this});
  if(!this.destroyed){
   if(onClientRequestStartChannel.hasSubscribers)process.nextTick(()=>onClientRequestStartChannel.publish({request:this}));
   this.#connection=this.#open();
   this.#connection.catch(e=>this.destroy(e));
   if(this.getHeader('expect')){
     try{this._implicitHeader()}catch(e){this.destroy();throw e}
   }
  }
 }
 #connection;
 #connectedState;
 #expectRequest;
 get path(){return this._path}
 set path(value){this._path=value}
 clearTimeout(cb){return this.setTimeout(0,cb)}
 setNoDelay(value=true){if(this.socket)this.socket.setNoDelay(value);else this.once('socket',s=>s.setNoDelay(value));return this}
 setSocketKeepAlive(value=false,delay=0){if(this.socket)this.socket.setKeepAlive(value,delay);else this.once('socket',s=>s.setKeepAlive(value,delay));return this}
 _implicitHeader(){
   if(this.#dispatch)return;
   if(this.getHeader('expect')){
     // Expect sends the request line and fields ahead of the upload. Keep
     // arrays and Cookie row boundaries stable while the socket is pending.
     const method=String(this.method),path=String(this.path);
     const headers=new Map();
     for(const [key,entry] of this.headers){
       const value=Array.isArray(entry.value)?Array.from(entry.value,String):String(entry.value);
       validateHeaderName(entry.name);
       for(const part of Array.isArray(value)?value:[value])checkField(this._validation,entry.name,part);
       const copy={name:entry.name,value};
       if(entry.cookies)copy.cookies=entry.cookies.map(({name,offset})=>({name,offset}));
       headers.set(key,copy);
     }
     this.#expectRequest={headers,method,path};
     this.headersSent=true;
     if(headers.has('content-length')){
       this.#expectLength=String(headers.get('content-length').value);
       this.#expectWritten=this.length;
     }
   }
   const headers=this.#expectRequest?.headers??this.headers;
   const method=this.#expectRequest?.method??this.method;
   this.#chunked=!headers.has('content-length')&&
     (!['GET','HEAD','DELETE','OPTIONS','TRACE','CONNECT'].includes(method)||headers.has('transfer-encoding'));
   this.#dispatch=this.start();
   this.#dispatch.catch(e=>this.destroy(e));
 }
 setTimeout(ms,cb){this.timeoutMs=ms;if(cb)this.once('timeout',cb);if(this.socket)this.socket.setTimeout(ms);return this}
 #dispatch;
 #assigned;
 onSocket(socket,err){
   if(this.destroyed){socket?.destroy();return}
   if(this.#assigned){
     const done=this.#assigned;
     this.#assigned=undefined;
     if(!err)this.socket=socket;
     done(socket,err);
   }else if(err)this.destroy(err);
   else if(this.socket&&this.socket!==socket)socket.destroy();
   else {this.socket=socket;this.emit('socket',socket)}
 }
 #chunked=false;
 #expectLength;
 #expectWritten=0;
 #expectSocket;
 #sentBytes=0;
 #tailSent=false;
 #responded=false;
 #earlyResponse=false;
 #ending=false;
 #framed;
 end(chunk,encoding,callback){
  this.#ending=true;
  try{return super.end(chunk,encoding,callback)}
  finally{this.#ending=false}
 }
 #tail(){
   const fields=this._trailers.map(([k,v])=>k+': '+v+'\r\n').join('');
   return '0\r\n'+fields+'\r\n';
 }
 #sendChunk(chunk,cb){
  const socket=this.socket;
  if(this.#responded||this.destroyed||socket&&socket._httpMessage!==this)return cb();
  if(!socket||socket.destroyed)return cb(error('ECONNRESET','socket closed'));
  socket.write(chunk.length.toString(16)+'\r\n');
  if(this.#responded||this.destroyed||socket._httpMessage!==this)return cb();
  if(socket.destroyed)return cb(error('ECONNRESET','socket closed'));
  // net.Socket sends one bounded native slice at a time and retains the
  // original view until completion. Do not copy or queue every slice here.
  socket.write(chunk);
  if(this.#responded||this.destroyed||socket._httpMessage!==this)return cb();
  if(socket.destroyed)return cb(error('ECONNRESET','socket closed'));
  socket.write('\r\n',cb);
 }
 #bodyCallback(cb){
   // This writable has autoDestroy disabled. Settle on a fresh stack so
   // _destroy owns the socket and the write callback precedes 'error'.
   let called=false;
   return err=>{
     if(called)return;
     called=true;
     if(!err)return cb();
     context.enqueueMicrotask(()=>{
       this.destroy(err);
       cb(err);
     });
   };
 }
 _write(chunk,encoding,cb){
   if(!chunk.length||this.#responded)return cb();
   cb=this.#bodyCallback(cb);
   if(this.#expectLength!==undefined){
     const next=this.#expectWritten+chunk.length;
     if(next>MAX_BODY)return cb(error('EFBIG','buffered request body limit'));
     if(next>Number(this.#expectLength))return cb(error('ERR_HTTP_CONTENT_LENGTH_MISMATCH','content length mismatch'));
     this.#expectWritten=next;
     this.length=next;
     this.#dispatch.then(()=>{
       if(this.#responded||this.destroyed)return cb();
       const socket=this.#expectSocket;
       if(!socket||socket!==this.socket||socket._httpMessage!==this||socket.destroyed)return cb(error('ECONNRESET','socket closed'));
       try{
         socket.write(chunk,cb);
         this.#sentBytes+=chunk.length;
       }catch(e){cb(e)}
     },cb);
     return;
   }
   if(this.#dispatch&&!this.#chunked)return cb(error('ERR_HTTP_CONTENT_LENGTH_MISMATCH','content length mismatch'));
   this.length+=chunk.length;
   // An actual streamed body needs framing even on a method that normally
   // has no payload. With no body, GET still sends neither TE nor length.
   if(!this.hasHeader('content-length')){
     this.#chunked=true;
     // As for a corked end(data), submit a small complete request in one
     // write. A peer may close immediately after returning its response.
     if(this.#ending&&!this.#dispatch&&chunk.length<=65536){
       this.#framed=chunk;
       this.#dispatch=this.start();
       this.#dispatch.then(()=>cb(),cb);
       return;
     }
     this.#dispatch??=this.start();
     this.#dispatch.then(()=>{
       try{this.#sendChunk(chunk,cb)}catch(e){cb(e)}
     },cb);
     return;
   }
   if(this.length>MAX_BODY)return cb(error('EFBIG','buffered request body limit'));
   this.chunks.push(Buffer.from(chunk));
   // A request with a fixed length is complete on the wire before end().
   // Keep the writable side open for a later empty end(), but never resend.
   if(this.hasHeader('content-length')&&String(this.getHeader('content-length'))===String(this.length)){
     this.#dispatch=this.start();
     this.#dispatch.catch(e=>this.destroy(e));
   }
   cb();
 }
 _final(cb){
  cb=this.#bodyCallback(cb);
  if(this.#expectLength!==undefined){
    this.#dispatch.then(()=>{
      if(!this.#responded&&(this.#expectWritten!==Number(this.#expectLength)||this.#sentBytes!==this.#expectWritten))return cb(error('ERR_HTTP_CONTENT_LENGTH_MISMATCH','content length mismatch'));
      cb();
    },cb);
    return;
  }
  if(!this.#dispatch&&this.hasHeader('trailer')&&!this.hasHeader('content-length'))this._implicitHeader();
  if(this.#chunked){
    if(this.#framed){this.#framed=undefined;cb();return}
    this.#dispatch.then(()=>{
     const socket=this.socket;
     if(this.#responded||this.destroyed||socket?._httpMessage!==this)return cb();
     try{
       socket.write(this.#tail(),'latin1',cb);
       this.#tailSent=true;
     }catch(e){cb(e)}
    },cb);return
  }
  (this.#dispatch??=this.start()).then(()=>cb(),cb)
 }
 abort(){
  if(this.aborted)return;
  this.aborted=true;
  this.#fetchTiming?.finish();
  process.nextTick(()=>this.emit('abort'));
  this.destroy();
 }
 destroy(e){
  if(this.destroyed)return this;
  if(this.writableFinished&&this.res?.complete){
   this.destroyed=true;
   this.res.resume();
   return this;
  }
  return super.destroy(e);
 }
 _destroy(e,cb){
  // A cancelled waiter is removed by the agent without receiving a socket.
  // Settle start() and its pending _final even if no slot ever becomes free.
  const assign=this.#assigned;
  this.#assigned=undefined;
  if(assign)assign(null,e||error('ECONNRESET','socket hang up'));
  const pending=this.#socketClosePending;
  if(e)this.#requestError??=e;
  this.res?.resume();
  if(pending&&e)process.nextTick(()=>this.#emitRequestError());
  if(this.socket?._httpMessage===this)this.socket.destroy();
  cb(pending?null:e);
  if(!pending)process.nextTick(()=>this.#emitClose());
 }
 #applicationDuplex;
 async #open(){
   const requestScope=context.snapshot();
   if(this.destroyed)return;
   let ip=this.options.hostname||this.options.host||this.options.lookup?this.host:'127.0.0.1';
   const family=this.options.family==='IPv6'?6:this.options.family==='IPv4'?4:this.options.family;
   if(ip==='localhost'&&!this.options.lookup)ip=family===6?'::1':'127.0.0.1';
   const config=this.agent?.[route];
   const proxy=config&&!this.options.socketPath&&!config.bypass(ip,this.port)?config:null;
   // Check before DNS or Agent acquisition, then check the exact wire target
   // again after socket assignment. Only the native host chooses the policy.
   const {method,protocol,host,port,path}=this;
   const unsupported=!!(proxy||this.options.socketPath||this.options.lookup||this.options.createConnection);
   const header=this.getHeader('host')??(Array.isArray(this.options.headers)?host+':'+port:'');
   const managed=rpc('http.authorize',method,protocol,host,port,path,header,unsupported);
   const snapshot=managed?{host,protocol,port}:null;
   if(!this.options.socketPath&&(proxy||!this.options.lookup)&&!net.isIP(ip)){const r=await dns.promises.lookup(ip,{family:family||0});ip=r.address}
   if(this.destroyed)return;
   const target={host:ip,port:this.port,path:this.options.socketPath,lookup:this.options.lookup,
    family,hints:this.options.hints,localAddress:this.options.localAddress??this.agent?.options?.localAddress,
    localPort:this.options.localPort??this.agent?.options?.localPort,
    autoSelectFamily:this.options.autoSelectFamily};
   if(this.#highWaterMark!==undefined)target.highWaterMark=this.#highWaterMark;
   if(proxy){
     target.host=proxy.host;
     target.port=proxy.port;
     target.lookup=undefined;
     target[route]={ip,port:this.port,secureProxy:proxy.secureProxy,auth:proxy.auth};
   }
   const secure=this.protocol==='https:';
   if(secure){
     // Pass the same TLS policy to Agent selection and to the direct dial.
     // Never spread request options over the authorized transport endpoint.
     target.servername=this.options.servername||this.agent?.options?.servername||this.host;
     for(const key of ['ca','rejectUnauthorized','checkServerIdentity','session','secureContext',
       'ALPNProtocols','minVersion','maxVersion','secureProtocol','secureOptions']){
       const value=this.options[key]===undefined?this.agent?.options?.[key]:this.options[key];
       if(value!==undefined)target[key]=value;
     }
     if(target.checkServerIdentity!==undefined&&target.checkServerIdentity!==require('./tls-identity.ts').checkServerIdentity){
       delete target.session;
     }
   }
   const pooled=!proxy&&!this.options.createConnection&&this.agent?.addRequest;
   let earlySocketError=false;
   const earlyError=e=>{earlySocketError=true;this.destroy(e)};
   let earlyClosed=false;
   const earlyClose=()=>{earlySocketError=true;this.destroy(error('ECONNRESET','socket hang up'))};
   const earlySocketClose=()=>{earlyClosed=true;earlyClose()};
   let socket;
   const assignedConnection=pooled||(!proxy&&this.options.createConnection);
   if(assignedConnection){
     socket=await new Promise((resolve,reject)=>{
       let settled=false;
       const assign=(socket,err)=>{
         if(settled)return;
         settled=true;
         if(err)return reject(err);
         try{
           socket.once('error',earlyError);
           socket.once('close',earlySocketClose);
           socket.once('end',earlyClose);
         }catch(reason){
           // A custom connection can reject one of these subscriptions.
           // Settle even when it was delivered by an asynchronous callback.
           reject(reason);
           socket?.removeListener?.('error',earlyError);
           socket?.removeListener?.('close',earlySocketClose);
           socket?.removeListener?.('end',earlyClose);
           return;
         }
         resolve(socket);
       };
       if(pooled){
         this.#assigned=assign;
         this.agent.addRequest(this,{...target,host:this.host,_resolvedHost:target.host,socketPath:this.options.socketPath});
       }else{
         const value=this.options.createConnection(target,(err,socket)=>assign(socket,err));
         if(value)assign(value);
       }
     });
   }else socket=secure?tls.connect(target):net.createConnection(target);
   if(this.destroyed){
     if(assignedConnection){
       socket.removeListener('close',earlySocketClose);
       socket.removeListener('end',earlyClose);
     }
     if(pooled&&this.reusedSocket&&!earlySocketError&&!socket.errored&&!socket.destroyed&&socket.writable){
       socket.removeListener('error',earlyError);
       if(this.socket===socket)this.socket=null;
       socket.emit('free');
     }else{
       if(assignedConnection){
         if(earlyClosed)socket.removeListener('error',earlyError);
         else socket.once('close',()=>socket.removeListener('error',earlyError));
       }
       socket.destroy();
     }
     return;
   }
   this.socket=socket;
   if(assignedConnection&&!pooled&&!proxy&&!snapshot&&!(socket instanceof net.Socket)&&socket instanceof require('stream').Duplex)this.#applicationDuplex=socket;
   // The native bridge restores the socket scope for reads, writes and
   // close events. A newly assigned request can belong to another ALS run.
   if(pooled&&socket instanceof net.Socket)socket._scope=requestScope;
   socket._httpMessage=this;
   const timeout=this.timeoutCb=()=>this.emit('timeout');
   socket.once('timeout',timeout);
   // An abort after assignment may bypass start() entirely. Keep the error
   // handler until the transport has actually reported its close.
   const beforeStartClose=()=>{
     socket.removeListener('error',earlyError);
     socket.removeListener('end',earlyClose);
     socket.removeListener('timeout',timeout);
     earlyClose();
   };
   if(assignedConnection)socket.removeListener('close',earlySocketClose);
   else{
     socket.once('error',earlyError);
     socket.once('end',earlyClose);
   }
   socket.once('close',beforeStartClose);
   if(this.timeoutMs)socket.setTimeout(this.timeoutMs);
   if(!pooled)await Promise.resolve();
   this.#connectedState={socket,ip,proxy,secure,pooled,timeout,earlyError,earlyClose,beforeStartClose,snapshot};
   if(!this.destroyed)this.emit('socket',socket);
   return this.#connectedState;
 }
 async start(){
   const state=this.#connectedState??await this.#connection;
   this.#connectedState=undefined;
   if(!state||this.destroyed)return;
   const {socket,ip,proxy,secure,pooled,timeout,earlyError,earlyClose,beforeStartClose,snapshot}=state;
   const frozen=this.#expectRequest?.headers;
   const hasHeader=key=>frozen?frozen.has(key):this.hasHeader(key);
   const getHeader=key=>frozen?frozen.get(key)?.value:this.getHeader(key);
   const setInternalHeader=(name,value)=>{
     if(!frozen)return this.setHeader(name,value);
     validateHeaderName(name);
     checkField(this._validation,name,String(value));
     if(value===undefined)validateHeaderValue(name,value);
     const key=name.toLowerCase();
     frozen.set(key,{name,value});
     this.headers.set(key,{name,value});
   };
   if(!hasHeader('host')&&Array.isArray(this.options.headers)&&this.options.setDefaultHeaders!==false&&this.options.setHost!==false){
     setInternalHeader('Host',this.host+':'+this.port);
   }
   // A finite socket limit lets an agent hand the connection straight to
   // a waiting request even when idle keep-alive is disabled.
   const canPool=pooled&&(this.agent.keepAlive||Number.isFinite(this.agent.maxSockets));
   if(this.options.setDefaultHeaders!==false&&!hasHeader('connection'))setInternalHeader('Connection',canPool?'keep-alive':'close');
   if(hasHeader('transfer-encoding')&&(!this.#chunked||hasHeader('content-length')||String(getHeader('transfer-encoding')).toLowerCase()!=='chunked'))throw error('HPE_UNEXPECTED_CONTENT_LENGTH','ambiguous request framing');
   if(this.#chunked&&!hasHeader('transfer-encoding'))setInternalHeader('Transfer-Encoding','chunked');
   if(!this.#chunked&&hasHeader('trailer'))throw error('ERR_HTTP_TRAILER_INVALID','Trailers are invalid with this transfer encoding');
   if(this.#expectLength!==undefined){
     if(!hasHeader('content-length')||!/^\d+$/.test(this.#expectLength)||String(getHeader('content-length'))!==this.#expectLength||this.#expectWritten>Number(this.#expectLength))throw error('ERR_HTTP_CONTENT_LENGTH_MISMATCH','content length mismatch');
     if(Number(this.#expectLength)>MAX_BODY||this.#expectWritten>MAX_BODY)throw error('EFBIG','buffered request body limit');
   }else if(hasHeader('content-length')&&(!/^\d+$/.test(String(getHeader('content-length')))||Number(getHeader('content-length'))!==this.length))throw error('ERR_HTTP_CONTENT_LENGTH_MISMATCH','content length mismatch');
   if(this.length&&!this.#chunked&&!hasHeader('content-length'))setInternalHeader('Content-Length',String(this.length));
   let path=this.#expectRequest?.path??this.path;
   if(proxy&&this.protocol==='http:'){
     // Forward only the numeric destination authorized by Rust. Keep the
     // original host header for virtual hosting, including non-default ports.
     path='http://'+(net.isIP(ip)===6?'['+ip+']':ip)+(this.port===80?'':':'+this.port)+path;
     if(proxy.auth&&!hasHeader('proxy-authorization'))setInternalHeader('Proxy-Authorization','Basic '+proxy.auth);
   }
   const method=this.#expectRequest?.method??String(this.method),target=String(path);
   let raw=method+' '+target+' HTTP/1.1\r\n';
   const hosts=[];
   let connectionClose=false;
   for(const {name,value,cookies} of (frozen??this.headers).values()){
     const values=Array.isArray(value)?value:[value];
     if(name.toLowerCase()==='cookie'){
       const rows=cookies??[{name,offset:0}];
       for(let i=0;i<rows.length;i++){
         const parts=values.slice(rows[i].offset,rows[i+1]?.offset);
         if(parts.length)raw+=rows[i].name+': '+(parts.length===1?String(parts[0]):parts.join('; '))+'\r\n';
       }
       continue;
     }
     for(const x of values){
       const text=String(x);
       if(snapshot&&name.toLowerCase()==='host')hosts.push(text);
       if(name.toLowerCase()==='connection'&&/(?:^|,)\s*close\s*(?:,|$)/i.test(text))connectionClose=true;
       raw+=name+': '+text+'\r\n';
     }
   }
   raw+='\r\n';if(raw.length>16384)throw error('HPE_HEADER_OVERFLOW','outgoing header budget');
   let parser=acquireParser();let res,done=false,bodyBytes=0,interim=false,upgrading=false;
   let requestWritten=false,settleUpgrade;
   const responseTimeout=()=>{if(socket._httpMessage===this)res.emit('timeout')};
   const fail=e=>{
     if(socket._httpMessage!==this||this.#errorEmitted)return;
     if(done&&res?.complete){
       // The transport can still fail between parser completion and release.
       this.#requestError??=e;
       this.#emitRequestError();
       if(!socket.destroyed)socket.destroy();
       return;
     }
     if(done||this.destroyed)return;
     done=true;
     this.destroy(e);
     this.#emitRequestError();
   };
   parser[HTTPParser.kOnHeadersComplete]=info=>{
      if(done)throw error('HPE_INVALID_CONSTANT','unexpected response after completion');
      if(info.upgrade||info.statusCode===101){
        // Only application-supplied Duplex transports can leave this parser.
        // A substring match by the provider is not a Connection token.
        let connectionUpgrade=false,protocol=false;
        for(let i=0;i<info.headers.length;i+=2){
          const k=info.headers[i].toLowerCase(),v=info.headers[i+1];
          if(k==='connection'&&/(?:^|,)[ \t]*upgrade[ \t]*(?:,|$)/i.test(v))connectionUpgrade=true;
          if(k==='upgrade'&&v.trim())protocol=true;
        }
        if(!requestWritten||!info.upgrade||info.statusCode!==101||!connectionUpgrade||!protocol||
           method==='CONNECT'||this.#applicationDuplex!==socket)
          throw error('ENOTSUP','protocol upgrade not installed');
        upgrading=true;
      }
      if(!upgrading&&info.statusCode>=100&&info.statusCode<200){
        interim=true;
        this.#fetchTiming?.interim(parser.offset < parser.end);
        if(info.statusCode===100)this.emit('continue');
        this.emit('information',{statusCode:info.statusCode,statusMessage:info.statusMessage,
          httpVersion:info.versionMajor+'.'+info.versionMinor,httpVersionMajor:info.versionMajor,httpVersionMinor:info.versionMinor,
          headers:joined(info.headers,!!this.options.joinDuplicateHeaders),rawHeaders:info.headers.slice()});
        return true;
      }
      if(res)throw error('HPE_INVALID_CONSTANT','duplicate response');
      const lengths=[],transfers=[];
      for(let i=0;i<info.headers.length;i+=2){const k=info.headers[i].toLowerCase(),v=info.headers[i+1];validateHeaderName(k);checkField(this._validation,k,v);
        this.#fetchTiming?.header(k,v);
        if(k==='content-length')lengths.push(v);if(k==='transfer-encoding')transfers.push(v);
      }
      if(lengths.length>1||transfers.length>1||(lengths.length&&transfers.length)||lengths.some(v=>!/^\d+$/.test(v)))throw error('HPE_UNEXPECTED_CONTENT_LENGTH','ambiguous HTTP framing');
      if(transfers.length&&transfers[0].toLowerCase()!=='chunked')throw error('HPE_INVALID_TRANSFER_ENCODING','unsupported response framing');
      if(lengths.length&&Number(lengths[0])>MAX_BODY)throw error('EFBIG','response body limit');
      res=new IncomingMessage(socket);res.joinDuplicateHeaders=!!this.options.joinDuplicateHeaders;this.res=res;res.statusCode=info.statusCode;res.statusMessage=info.statusMessage;res.httpVersionMajor=info.versionMajor;res.httpVersionMinor=info.versionMinor;res.httpVersion=info.versionMajor+'.'+info.versionMinor;res.rawHeaders=info.headers.slice();
      this.#responded=true;
      this.#earlyResponse=this.#chunked?!this.#tailSent:this.#sentBytes!==(this.#expectLength===undefined?this.length:Number(this.#expectLength));
      res.req=this;
      if(upgrading){
        res.upgrade=true;
        return 2;
      }
      socket.on('timeout',responseTimeout);
      this.#fetchTiming?.headersReceived(info.statusCode);
      const release=()=>{
        if(!done||!parser||!res.complete||socket._httpMessage!==this)return;
        socket.removeListener('timeout',timeout);
        socket.removeListener('timeout',responseTimeout);
        const keepAlive=canPool&&!this.#earlyResponse&&info.shouldKeepAlive&&!socket.destroyed&&!res.aborted&&
          !connectionClose&&
          parser.state==='RESPONSE_LINE'&&!parser.line;
        if(keepAlive&&!this.writableFinished&&!this.destroyed){
          this.once('finish',release);
          return;
        }
        const reusable=keepAlive&&this.writableFinished&&!socket.writableLength&&!socket.writableNeedDrain;
        if(!reusable){
          // Wait for previously accepted socket writes (including a TLS
          // shutdown) before the normal close path releases the parser.
          if(!socket.destroyed&&socket.writable){
            if(typeof socket.destroySoon==='function')socket.destroySoon();
            else socket.end();
          }
          return;
        }
        cleanup();
        this.#socketClosePending=false;
        this.destroyed=true;
        res.socket=null;
        // User end handlers may destroy the socket before the queue advances.
        process.nextTick(()=>{
          this.#emitClose();
          if(!socket.destroyed&&socket._httpMessage===this)socket.emit('free');
        });
      };
      res.once('end',release);
      if(onClientResponseFinishChannel.hasSubscribers)onClientResponseFinishChannel.publish({request:this,response:res});
      if(this.aborted||!(this.#fetchTiming
        ?this.#fetchTiming.response(()=>this.emit('response',res))
        :this.emit('response',res)))res.resume();
      return method==='HEAD'||info.statusCode===204||info.statusCode===304;
   };
   parser[HTTPParser.kOnHeaders]=fields=>res?._receiveTrailers(fields.slice());
   parser[HTTPParser.kOnBody]=(chunk,offset,length)=>{if(!res||done)return;bodyBytes+=length;if(bodyBytes>MAX_BODY)throw error('EFBIG','response body limit');if(!res.push(chunk.subarray(offset,offset+length)))socket.pause()};
   parser[HTTPParser.kOnMessageComplete]=()=>{
     if(interim){interim=false;return}
     if(upgrading)return;
     if(done||!res)return;
     done=true;
     res.complete=true;
     this.#fetchTiming?.finish(bodyBytes);
     res.push(null);
   };
   const onData=chunk=>{
     if(!parser)return;
     try{
       if(!res&&!done&&chunk.length)this.#fetchTiming?.receiveHeaders();
       const r=parser.execute(chunk);
       if(r instanceof Error)throw r;
       if(!upgrading||this.destroyed||socket._httpMessage!==this)return;
       const head=chunk.subarray(r);
       settleUpgrade?.();
       settleUpgrade=undefined;
       done=true;
       res.complete=true;
       if(!this.listenerCount('upgrade')){
         socket.destroy();
         return;
       }
       cleanup();
       this.#socketClosePending=false;
       this.#applicationDuplex=undefined;
       this.upgradeOrConnect=true;
       socket._httpMessage=null;
       socket.readableFlowing=null;
       try{
         socket.emit('agentRemove');
         this.emit('upgrade',res,socket,head);
       }finally{
         this.destroyed=true;
         this.#emitClose();
       }
     }catch(e){if(upgrading&&socket._httpMessage!==this)throw e;if(done)socket.destroy();else fail(e)}
   };
   const onEnd=()=>{
     if(!parser||socket._httpMessage!==this)return;
     try{
       if(!res){
         done=true;
         if(!this.#requestError&&!this.#errorEmitted){
           this.#requestError=error('ECONNRESET','socket hang up');
           this.#emitRequestError();
         }
         return;
       }
       if(done||this.destroyed)return;
       try{parser.finish()}catch(e){fail(e)}
     }finally{
       if(socket._httpMessage===this)socket.destroy();
     }
   };
   const cleanup=()=>{
     socket.removeListener('data',onData);
     socket.removeListener('end',onEnd);
     socket.removeListener('error',fail);
     socket.removeListener('timeout',timeout);
     socket.removeListener('timeout',responseTimeout);
     socket.removeListener('close',onClose);
     const finished=parser;
     parser=null;
     if(finished)context.enqueueMicrotask(()=>releaseParser(finished));
   };
   const onClose=()=>{
     cleanup();
     this.#socketClosePending=false;
     if(!res&&!this.#requestError&&!this.#errorEmitted)this.#requestError=error('ECONNRESET','socket hang up');
     done=true;
     this.destroyed=true;
     this.#emitRequestError();
     if(res&&!res.complete){
       const reset=error('ECONNRESET','aborted');
       if(this.#requestError)Object.defineProperty(reset,'cause',{value:this.#requestError,writable:true,configurable:true});
       res.destroy(reset);
     }
     this.#emitClose();
   };
   this.#socketClosePending=true;
   socket.on('data',onData);
   socket.on('end',onEnd);
   socket.on('error',fail);
   socket.once('close',onClose);
   socket.removeListener('error',earlyError);
   socket.removeListener('close',beforeStartClose);
   socket.removeListener('end',earlyClose);
   const ready=new Promise((resolve,reject)=>{
    const event=secure?'secureConnect':'connect';
    let waiting=true;
    const detach=()=>{
     if(!waiting)return false;
     waiting=false;
     socket.removeListener('error',failed);
     socket.removeListener('close',closed);
     socket.removeListener(event,send);
     return true;
    };
    const failed=e=>{if(detach())reject(e)};
    const closed=()=>failed(error('ECONNRESET','socket closed before connect'));
    const send=()=>{
     if(!detach())return;
     if(this.destroyed||socket._httpMessage!==this||socket.destroyed){
       reject(error('ECONNRESET','socket closed before request'));
       return;
     }
     if(snapshot){
       const {protocol,host,port}=snapshot;
       const changed=this.host!==host||this.port!==port||this.protocol!==protocol||hosts.length!==1;
       try{rpc('http.authorize',method,protocol,host,port,target,hosts[0],changed,socket._id)}
       catch(e){fail(e);reject(e);return}
     }
     if(this.#responded){this.chunks=[];resolve();return}
     this.#fetchTiming?.sent();
     this.headersSent=true;
     try{
       // A Duplex may reply synchronously inside its first write. Before
       // this point the ready promise still belongs to the connect path.
       settleUpgrade=resolve;
       requestWritten=true;
       if(this.#framed){
         const head=Buffer.from(raw+this.#framed.length.toString(16)+'\r\n','latin1');
         const tail=Buffer.from('\r\n'+this.#tail(),'latin1');
         socket.write(Buffer.concat([head,this.#framed,tail]),err=>err?reject(err):resolve());
         this.#tailSent=true;
         return;
       }
       socket.write(Buffer.from(raw,'latin1'));
       if(this.#expectLength!==undefined)this.#expectSocket=socket;
       for(const chunk of this.chunks){
         if(this.#responded||this.destroyed||socket._httpMessage!==this)break;
         if(socket.destroyed)throw error('ECONNRESET','socket closed');
         socket.write(chunk);
         this.#sentBytes+=chunk.length;
       }
       this.chunks=[];resolve();
     }catch(e){reject(e)}
    };
    if(this.reusedSocket||(!socket.connecting&&(!secure||socket.secureConnecting===false)))send();
    else{
     socket.once('error',failed);
     socket.once('close',closed);
     socket.once(event,send);
    }
   });
   return ready;
 }
}
function requestFor(protocol,input,o,cb){if(typeof input==='function'){cb=input;input={}}if(typeof o==='function'){cb=o;o={}}return new ClientRequest(parseOptions(input,o,protocol),cb)}
const request=(input,o,cb)=>requestFor('http:',input,o,cb);
function get(...args){const r=request(...args);r.end();return r}
module.exports={setGlobalProxyFromEnv,setMaxIdleHTTPParsers,isValidHeaderName,isValidHeaderValue,maxHeaderSize,request,get,requestFor,Agent,globalAgent,ClientRequest,OutgoingMessage,IncomingMessage,STATUS_CODES,METHODS,validateHeaderName,validateHeaderValue};
Object.assign(module.exports,require('./http-server.cjs')(module.exports));
const {MessageEvent,CloseEvent}=require("./message-events.ts");
Object.assign(module.exports,{MessageEvent,CloseEvent,WebSocket:require("./websocket.ts").WebSocket});
