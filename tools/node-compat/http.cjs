// HTTP/1.1 client semantics on the scoped TCP/TLS provider. The
// separate native listener uses Hyper; no redirect policy or proxy bypass.
const {Writable}=require('stream'),{EventEmitter}=require('events'),{Buffer}=require('buffer');
const {route,validateEnv,proxyConfig}=require('./http-proxy.ts');
const {HTTPParser}=require('http-parser-js');
const {IncomingMessage:UpstreamIncomingMessage}=require('./vendor/gjsify-http/incoming-message.ts');
const {STATUS_CODES,METHODS:UPSTREAM_METHODS}=require('./vendor/gjsify-http/constants.ts');
const {validateHeaderValue,isValidHeaderName,isValidHeaderValue}=require('./http-headers.ts');
const {validateHeaderName}=require('./vendor/gjsify-http/validators.ts');
const net=require('./net.cjs'),tls=require('./tls.cjs'),dns=require('./dns.cjs');
const {URL}=require('whatwg-url');
const METHODS=[...UPSTREAM_METHODS.filter(m=>m!=='PRI'),'QUERY'].sort();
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
 parser.maxHeaderSize=16384;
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
  _read(){this.socket?.resume()}
  destroy(e){const done=this.complete;const result=super.destroy(e);if(done)this.aborted=false;return result}
}
class Agent extends EventEmitter{
 constructor(options={},protocol='http:'){
  super();
  this.options=options;
  this.protocol=protocol;
  this.defaultPort=80;
  this.keepAlive=!!options.keepAlive;
  this.sockets=new Set();
  this[route]=proxyConfig(options.proxyEnv,protocol);
 }
 destroy(){for(const s of this.sockets)s.destroy();this.sockets.clear()}
}
const globalAgent=new Agent();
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
 return o;
}
class OutgoingMessage extends Writable {
 constructor(){super({autoDestroy:false});this.headers=new Map();this.headersSent=false;this.socket=null;}
 setHeader(k,v){validateHeaderName(k);for(const x of Array.isArray(v)?v:[v])validateHeaderValue(k,String(x));if(v===undefined)validateHeaderValue(k,v);if(this.headersSent)throw error('ERR_HTTP_HEADERS_SENT','headers already sent');this.headers.set(k.toLowerCase(),{name:k,value:v});return this}
 getHeader(k){return this.headers.get(String(k).toLowerCase())?.value}
 getHeaders(){return Object.fromEntries([...this.headers].map(([k,v])=>[k,v.value]))}
 getHeaderNames(){return Object.keys(Object.fromEntries(this.headers))}
 getRawHeaderNames(){return this.getHeaderNames().map(k=>this.headers.get(k).name)}
 hasHeader(k){return this.headers.has(String(k).toLowerCase())}
 removeHeader(k){if(this.headersSent)throw error('ERR_HTTP_HEADERS_SENT','headers already sent');this.headers.delete(String(k).toLowerCase())}
 _write(chunk,enc,cb){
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
 constructor(o,callback){
  super();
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
  this.protocol=o.protocol;this.host=o.hostname||o.host||'127.0.0.1';this.host=this.host.replace(/^\[|\]$/g,'');
  this.port=Number(o.port||(this.protocol==='https:'?443:80));if(!Number.isInteger(this.port)||this.port<=0||this.port>65535)throw error('ERR_SOCKET_BAD_PORT','invalid port');
  this.options=o;this.agent=o.agent===false?null:o.agent||(this.protocol==='https:'?require('./https.cjs'):module.exports).globalAgent;
  this.chunks=[];this.length=0;this.headersSent=false;this.aborted=false;this.socket=null;this.res=null;this.timeoutMs=o.timeout||0;
  if(o.socketPath!==undefined&&typeof o.socketPath!=='string')throw error('ERR_INVALID_ARG_TYPE','Invalid socket path');
  if(Array.isArray(o.headers)){
    const list=o.headers;
    if(!Array.isArray(list[0])&&list.length%2)throw error('ERR_INVALID_ARG_VALUE','Odd number of header elements');
    const pairs=Array.isArray(list[0])?list:Array.from({length:list.length/2},(_,i)=>[list[i*2],list[i*2+1]]);
    for(const [k,v] of pairs)this.setHeader(k,this.hasHeader(k)?[].concat(this.getHeader(k),v):v);
  }else if(o.headers)for(const [k,v] of Object.entries(o.headers))this.setHeader(k,v);
  if(!Array.isArray(o.headers)&&o.auth&&!this.hasHeader('authorization'))this.setHeader('Authorization','Basic '+Buffer.from(o.auth).toString('base64'));
  if(callback)this.once('response',callback);
  const signal=o.signal;
  if(signal!==undefined){
   if(!signal||typeof signal.aborted!=='boolean'||typeof signal.addEventListener!=='function'||typeof signal.removeEventListener!=='function')
    throw Object.assign(TypeError('Expected an AbortSignal'),{code:'ERR_INVALID_ARG_TYPE'});
   const onAbort=()=>this.destroy(require('./events.ts').abortError(signal));
   if(signal.aborted)onAbort();
   else{
    signal.addEventListener('abort',onAbort,{once:true});
    this.once('close',()=>signal.removeEventListener('abort',onAbort));
   }
  }
 }
 setTimeout(ms,cb){this.timeoutMs=ms;if(cb)this.once('timeout',cb);if(this.socket)this.socket.setTimeout(ms,()=>this.emit('timeout'));return this}
 #dispatch;
 #chunked=false;
 #sendChunk(chunk,cb){
  const socket=this.socket;
  if(!socket||socket.destroyed)return cb(error('ECONNRESET','socket closed'));
  socket.write(chunk.length.toString(16)+'\r\n');
  for(let offset=0;offset<chunk.length;offset+=65536)socket.write(chunk.subarray(offset,offset+65536));
  socket.write('\r\n',cb);
 }
 _write(chunk,encoding,cb){
   if(!chunk.length)return cb();
   if(this.#dispatch&&!this.#chunked)return cb(error('ERR_HTTP_CONTENT_LENGTH_MISMATCH','content length mismatch'));
   this.length+=chunk.length;
   if(this.length>MAX_BODY)return cb(error('EFBIG','request body limit'));
   if(!this.hasHeader('content-length')&&(!['GET','HEAD','DELETE','OPTIONS','TRACE','CONNECT'].includes(this.method)||this.hasHeader('transfer-encoding'))){
     this.#chunked=true;
     this.#dispatch??=this.start();
     this.#dispatch.then(()=>this.#sendChunk(chunk,cb),cb);
     return;
   }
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
  if(this.#chunked){this.socket.write('0\r\n\r\n',cb);return}
  (this.#dispatch??=this.start()).then(()=>cb(),e=>{this.destroy(e);cb()})}
 abort(){if(this.aborted)return;this.aborted=true;this.emit('abort');this.destroy()}
 _destroy(e,cb){this.socket?.destroy();if(this.res&&!this.res.complete)this.res.destroy(e||error('ECONNRESET','request destroyed'));cb(e)}
 async start(){
   if(this.destroyed)return;
   let ip=this.host;
   const config=this.agent?.[route];
   const proxy=config&&!this.options.socketPath&&!config.bypass(ip,this.port)?config:null;
   if(!this.options.socketPath&&(proxy||!this.options.lookup)&&!net.isIP(ip)){const r=await dns.promises.lookup(ip,{family:this.options.family||0});ip=r.address}
   if(this.destroyed)return;
   if(!Array.isArray(this.options.headers)&&!this.hasHeader('host')){const host=this.host.includes(':')?'['+this.host+']':(this.options.hostname||this.options.host||'localhost');this.setHeader('Host',host+((this.protocol==='https:'?443:80)===this.port?'':':'+this.port))}
   // A single request per connection: response framing cannot leak into a later request.
   if(!this.hasHeader('connection'))this.setHeader('Connection',this.agent?'keep-alive':'close');
   if(this.hasHeader('transfer-encoding')&&(!this.#chunked||this.hasHeader('content-length')||String(this.getHeader('transfer-encoding')).toLowerCase()!=='chunked'))throw error('HPE_UNEXPECTED_CONTENT_LENGTH','ambiguous request framing');
   if(this.#chunked)this.setHeader('Transfer-Encoding','chunked');
   if(this.hasHeader('content-length')&&(!/^\d+$/.test(String(this.getHeader('content-length')))||Number(this.getHeader('content-length'))!==this.length))throw error('ERR_HTTP_CONTENT_LENGTH_MISMATCH','content length mismatch');
   if(this.length&&!this.#chunked&&!this.hasHeader('content-length'))this.setHeader('Content-Length',String(this.length));
   let path=this.path;
   if(proxy&&this.protocol==='http:'){
     // Forward only the numeric destination authorized by Rust. Keep the
     // original host header for virtual hosting, including non-default ports.
     path='http://'+(net.isIP(ip)===6?'['+ip+']':ip)+(this.port===80?'':':'+this.port)+path;
     if(proxy.auth&&!this.hasHeader('proxy-authorization'))this.setHeader('Proxy-Authorization','Basic '+proxy.auth);
   }
   let raw=this.method+' '+path+' HTTP/1.1\r\n';
   for(const {name,value} of this.headers.values())for(const x of Array.isArray(value)?value:[value])raw+=name+': '+String(x)+'\r\n';
   raw+='\r\n';if(raw.length>16384)throw error('HPE_HEADER_OVERFLOW','outgoing header budget');
   const target={host:ip,port:this.port,path:this.options.socketPath,lookup:this.options.lookup,
    family:this.options.family,hints:this.options.hints,localAddress:this.options.localAddress,
    autoSelectFamily:this.options.autoSelectFamily};
   if(proxy){
     target.host=proxy.host;
     target.port=proxy.port;
     target.lookup=undefined;
     target[route]={ip,port:this.port,secureProxy:proxy.secureProxy,auth:proxy.auth};
   }
   const socket=this.protocol==='https:'?tls.connect({...target,servername:this.options.servername||this.options.hostname||this.options.host||'localhost',ca:this.options.ca??this.agent?.options?.ca,rejectUnauthorized:this.options.rejectUnauthorized??this.agent?.options?.rejectUnauthorized}):!proxy&&this.options.createConnection
      ? this.options.createConnection({host:ip,port:this.port},()=>{})
      :net.createConnection(target);
   this.socket=socket;if(this.agent?.sockets instanceof Set){this.agent.sockets.add(socket);socket.once('close',()=>this.agent.sockets.delete(socket))}
   if(this.timeoutMs)socket.setTimeout(this.timeoutMs,()=>this.emit('timeout'));
   let parser=acquireParser();let res,done=false,bodyBytes=0,interim=false;
   const fail=e=>{if(done)return;done=true;if(res&&!res.complete)res.destroy(e);else this.destroy(e);socket.destroy()};
   parser[HTTPParser.kOnHeadersComplete]=info=>{
      if(info.upgrade||info.statusCode===101)throw error('ENOTSUP','protocol upgrade not installed');
      if(info.statusCode>=100&&info.statusCode<200){interim=true;return true}
      if(res)throw error('HPE_INVALID_CONSTANT','duplicate response');
      res=new IncomingMessage();this.res=res;res.socket=socket;res.statusCode=info.statusCode;res.statusMessage=info.statusMessage;res.httpVersionMajor=info.versionMajor;res.httpVersionMinor=info.versionMinor;res.httpVersion=info.versionMajor+'.'+info.versionMinor;res.rawHeaders=info.headers.slice();
      const lengths=[],transfers=[];
      for(let i=0;i<info.headers.length;i+=2){const k=info.headers[i].toLowerCase(),v=info.headers[i+1];validateHeaderName(k);validateHeaderValue(k,v);
        if(k==='content-length')lengths.push(v);if(k==='transfer-encoding')transfers.push(v);
        if(k==='set-cookie')res.headers[k]=[...(res.headers[k]||[]),v];else res.headers[k]=res.headers[k]===undefined?v:res.headers[k]+', '+v;}
      if(lengths.length>1||transfers.length>1||(lengths.length&&transfers.length)||lengths.some(v=>!/^\d+$/.test(v)))throw error('HPE_UNEXPECTED_CONTENT_LENGTH','ambiguous HTTP framing');
      if(transfers.length&&transfers[0].toLowerCase()!=='chunked')throw error('HPE_INVALID_TRANSFER_ENCODING','unsupported response framing');
      if(lengths.length&&Number(lengths[0])>MAX_BODY)throw error('EFBIG','response body limit');
      res.once('close',()=>{if(!res.complete)socket.destroy()});this.emit('response',res);
      return this.method==='HEAD'||info.statusCode===204||info.statusCode===304;
   };
   parser[HTTPParser.kOnBody]=(chunk,offset,length)=>{if(!res||done)return;bodyBytes+=length;if(bodyBytes>MAX_BODY)throw error('EFBIG','response body limit');if(!res.push(chunk.subarray(offset,offset+length)))socket.pause()};
   parser[HTTPParser.kOnMessageComplete]=()=>{if(interim){interim=false;return}if(done||!res)return;done=true;res.complete=true;socket.removeListener('data',onData);res.push(null);socket.destroy();this.emit('close')};
   const onData=chunk=>{if(!parser)return;try{const r=parser.execute(chunk);if(r instanceof Error)fail(r)}catch(e){fail(e)}};socket.on('data',onData);
   socket.on('end',()=>{if(!parser)return;try{const r=parser.finish();if(r instanceof Error)fail(r);if(!done)fail(error('ECONNRESET','incomplete response'))}catch(e){fail(e)}});
   socket.on('error',fail);socket.once('close',()=>{
     socket.removeListener('data',onData);
     const finished=parser;
     parser=null;
     // close can fire inside execute(). Recycle only after the stack unwinds.
     queueMicrotask(()=>releaseParser(finished));
     if(!done)fail(error('ECONNRESET','socket closed'));
   });
   const ready=new Promise((resolve,reject)=>{
    const failed=e=>reject(e);
    const closed=()=>reject(error('ECONNRESET','socket closed before connect'));
    socket.once('error',failed);socket.once('close',closed);
    socket.once(this.protocol==='https:'?'secureConnect':'connect',()=>{
     socket.removeListener('error',failed);socket.removeListener('close',closed);
     this.headersSent=true;socket.write(Buffer.from(raw,'latin1'));
     for(const chunk of this.chunks)socket.write(chunk);
     this.chunks=[];resolve();
    });
   });
   this.emit('socket',socket);
   return ready;
 }
}
function requestFor(protocol,input,o,cb){if(typeof input==='function'){cb=input;input={}}if(typeof o==='function'){cb=o;o={}}return new ClientRequest(parseOptions(input,o,protocol),cb)}
const request=(input,o,cb)=>requestFor('http:',input,o,cb);
function get(...args){const r=request(...args);r.end();return r}
module.exports={setGlobalProxyFromEnv,setMaxIdleHTTPParsers,isValidHeaderName,isValidHeaderValue,maxHeaderSize:16384,request,get,requestFor,Agent,globalAgent,ClientRequest,OutgoingMessage,IncomingMessage,STATUS_CODES,METHODS,validateHeaderName,validateHeaderValue};
Object.assign(module.exports,require('./http-server.cjs')(module.exports));
const {MessageEvent,CloseEvent}=require("./message-events.ts");
Object.assign(module.exports,{MessageEvent,CloseEvent,WebSocket:require("./websocket.ts").WebSocket});
