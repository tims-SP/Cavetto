// HTTP/1.1 client semantics on the existing scoped TCP/TLS provider. No
// additional host authority, HTTP listener, redirect policy or proxy bypass.
const {Writable}=require('stream'),{EventEmitter}=require('events'),{Buffer}=require('buffer');
const {HTTPParser}=require('http-parser-js');
const {IncomingMessage:UpstreamIncomingMessage}=require('./vendor/gjsify-http/incoming-message.ts');
const {STATUS_CODES,METHODS:UPSTREAM_METHODS}=require('./vendor/gjsify-http/constants.ts');
const {validateHeaderName,validateHeaderValue}=require('./vendor/gjsify-http/validators.ts');
const net=require('./net.cjs'),tls=require('./tls.cjs'),dns=require('./dns.cjs');
const {URL}=require('whatwg-url');
const METHODS=[...UPSTREAM_METHODS.filter(m=>m!=='PRI'),'QUERY'].sort();
const MAX_BODY=8*1024*1024;
const error=(code,message)=>Object.assign(Error(message),{code});
class IncomingMessage extends UpstreamIncomingMessage {
  _read(){this.socket?.resume()}
  destroy(e){const done=this.complete;const result=super.destroy(e);if(done)this.aborted=false;return result}
}
class Agent extends EventEmitter{
 constructor(options={}){super();this.options=options;this.protocol='http:';this.defaultPort=80;this.keepAlive=false;this.sockets=new Set()}
 destroy(){for(const s of this.sockets)s.destroy();this.sockets.clear()}
}
const globalAgent=new Agent();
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
 _write(chunk,enc,cb){cb(error('ENOTSUP','base outgoing message has no transport'))}
}
class ClientRequest extends OutgoingMessage {
 constructor(o,callback){
  super();this.method=String(o.method||'GET').toUpperCase();validateHeaderName(this.method);
  this.path=o.path||'/';if(!this.path.startsWith('/')||/[^\x21-\x7e]/.test(this.path))throw error('ERR_UNESCAPED_CHARACTERS','invalid request target');
  this.protocol=o.protocol;this.host=o.hostname||o.host||'127.0.0.1';this.host=this.host.replace(/^\[|\]$/g,'');
  this.port=Number(o.port||(this.protocol==='https:'?443:80));if(!Number.isInteger(this.port)||this.port<=0||this.port>65535)throw error('ERR_SOCKET_BAD_PORT','invalid port');
  this.options=o;this.agent=o.agent===false?null:o.agent||globalAgent;
  this.chunks=[];this.length=0;this.headersSent=false;this.aborted=false;this.socket=null;this.res=null;this.timeoutMs=o.timeout||0;
  if(o.socketPath)throw error('ENOTSUP','Unix socket HTTP unsupported');
  if(o.headers)for(const [k,v]of Object.entries(o.headers))this.setHeader(k,v);
  if(o.auth&&!this.hasHeader('authorization'))this.setHeader('Authorization','Basic '+Buffer.from(o.auth).toString('base64'));
  if(callback)this.once('response',callback);
 }
 setTimeout(ms,cb){this.timeoutMs=ms;if(cb)this.once('timeout',cb);if(this.socket)this.socket.setTimeout(ms,()=>this.emit('timeout'));return this}
 _write(chunk,encoding,cb){this.length+=chunk.length;if(this.length>MAX_BODY){cb(error('EFBIG','request body limit'));return;}this.chunks.push(Buffer.from(chunk));cb()}
 _final(cb){this.start().then(()=>cb(),e=>cb(e))}
 abort(){if(this.aborted)return;this.aborted=true;this.emit('abort');this.destroy()}
 _destroy(e,cb){this.socket?.destroy();if(this.res&&!this.res.complete)this.res.destroy(e||error('ECONNRESET','request destroyed'));cb(e)}
 async start(){
   if(this.destroyed)return;
   let ip=this.host;
   if(!net.isIP(ip)){const r=await dns.promises.lookup(ip,{family:this.options.family||0});ip=r.address}
   if(this.destroyed)return;
   if(!this.hasHeader('host')){const host=this.host.includes(':')?'['+this.host+']':this.host;this.setHeader('Host',host+((this.protocol==='https:'?443:80)===this.port?'':':'+this.port))}
   // A single request per connection: response framing cannot leak into a later request.
   this.setHeader('Connection','close');
   if(this.hasHeader('transfer-encoding'))throw error('ENOTSUP','chunked request upload not implemented');
   if(this.hasHeader('content-length')&&(!/^\d+$/.test(String(this.getHeader('content-length')))||Number(this.getHeader('content-length'))!==this.length))throw error('ERR_HTTP_CONTENT_LENGTH_MISMATCH','content length mismatch');
   if(this.length&&!this.hasHeader('content-length'))this.setHeader('Content-Length',String(this.length));
   let raw=this.method+' '+this.path+' HTTP/1.1\r\n';
   for(const {name,value} of this.headers.values())for(const x of Array.isArray(value)?value:[value])raw+=name+': '+String(x)+'\r\n';
   raw+='\r\n';if(raw.length>16384)throw error('HPE_HEADER_OVERFLOW','outgoing header budget');
   const socket=this.protocol==='https:'?tls.connect({host:ip,port:this.port,servername:this.options.servername||this.host,rejectUnauthorized:this.options.rejectUnauthorized!==false}):net.createConnection({host:ip,port:this.port});
   this.socket=socket;if(this.agent?.sockets instanceof Set){this.agent.sockets.add(socket);socket.once('close',()=>this.agent.sockets.delete(socket))}
   if(this.timeoutMs)socket.setTimeout(this.timeoutMs,()=>this.emit('timeout'));
   const parser=new HTTPParser(HTTPParser.RESPONSE);parser.maxHeaderSize=16384;let res,done=false,bodyBytes=0,interim=false;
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
   const onData=chunk=>{try{const r=parser.execute(chunk);if(r instanceof Error)fail(r)}catch(e){fail(e)}};socket.on('data',onData);
   socket.on('end',()=>{try{const r=parser.finish();if(r instanceof Error)fail(r);if(!done)fail(error('ECONNRESET','incomplete response'))}catch(e){fail(e)}});
   socket.on('error',fail);socket.on('close',()=>{if(!done)fail(error('ECONNRESET','socket closed'))});
   socket.once(this.protocol==='https:'?'secureConnect':'connect',()=>{this.headersSent=true;socket.write(Buffer.from(raw,'latin1'));for(const chunk of this.chunks)socket.write(chunk);this.chunks=[];});
   this.emit('socket',socket);
 }
}
function requestFor(protocol,input,o,cb){if(typeof input==='function'){cb=input;input={}}if(typeof o==='function'){cb=o;o={}}return new ClientRequest(parseOptions(input,o,protocol),cb)}
const request=(input,o,cb)=>requestFor('http:',input,o,cb);
function get(...args){const r=request(...args);r.end();return r}
module.exports={request,get,requestFor,Agent,globalAgent,ClientRequest,OutgoingMessage,IncomingMessage,STATUS_CODES,METHODS,validateHeaderName,validateHeaderValue,createServer(){throw error('ENOTSUP','HTTP server provider not installed')}};
