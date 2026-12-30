const http=require('./http.cjs');
const {checkServerIdentity}=require('./tls-identity.ts');
const {hasDefaultOverride,getCACertificates}=require('./tls-ca.ts');
const {Buffer}=require('buffer');
const trustStores=new WeakMap();
let nextTrustStore=0;
const isolated=Symbol('per-request TLS identity check');
let nextCheck=0;
const customCheck=check=>check!==undefined&&check!==checkServerIdentity;
const Agent=require('./crypto-options.ts').callable(class Agent extends http.Agent{
 #sessions=new Map();
 constructor(o){super(o,'https:');this.maxCachedSessions=o?.maxCachedSessions;if(this.maxCachedSessions===undefined)this.maxCachedSessions=100}
 addRequest(req,options,port,localAddress){
  if(typeof options==='string')options={host:options,port,localAddress};
  const check=options?.checkServerIdentity===undefined?this.options.checkServerIdentity:options.checkServerIdentity;
  // A verifier can depend on changing application state. Even two requests
  // with the same function need separate handshakes, including queued work.
  if(customCheck(check))options={...options,[isolated]:++nextCheck};
  return super.addRequest(req,options);
 }
 getName(o={}){
  let name=super.getName(o)+':'+require('./http-agent.cjs').tlsName(o);
  if(o.ca===undefined&&hasDefaultOverride()){
   // setDefaultCACertificates replaces this frozen snapshot. Do not expose
   // the trust store itself in socket table keys.
   const roots=getCACertificates();
   if(!trustStores.has(roots))trustStores.set(roots,++nextTrustStore);
   name+=':roots:'+trustStores.get(roots);
  }
  return o[isolated]?name+':check:'+o[isolated]:name;
 }
 _free(socket,options){
  // A queued check owns its replacement connection, but that connection
  // may never enter the idle pool after its single request.
  return super._free(socket,options,!options[isolated]);
 }
 createConnection(options,cb){
  const target={...options,host:options._resolvedHost||options.host};
  const custom=customCheck(target.checkServerIdentity);
  if(custom)delete target.session;
  const reuse=!custom&&target.session===undefined&&this.maxCachedSessions>0;
  const key=reuse?this.getName(options):null;
  let ticket=this.#sessions.get(key);
  if(ticket)target.session=ticket;
  const socket=require('./tls.cjs').connect(target,cb);
  if(reuse){
   // Cache only opaque tokens reported after a verified native handshake.
   // The host independently checks the token against its current policy.
   socket.on('session',value=>{
    if(!socket.authorized||socket.destroyed||this.getName(options)!==key)return;
    if(!Buffer.isBuffer(value)||value.length!==32)return;
    // Native sessions::Registry retains at most 128 handles per generation.
    const limit=Math.min(128,Math.floor(this.maxCachedSessions));
    if(!(limit>0))return;
    if(!this.#sessions.has(key)){
     while(this.#sessions.size>=limit)this.#sessions.delete(this.#sessions.keys().next().value);
    }
    ticket=Buffer.from(value);
    this.#sessions.set(key,ticket);
   });
   socket.once('close',failed=>{
    // An older failed connection cannot evict a newer successful handshake.
    if((failed||socket.errored)&&this.#sessions.get(key)===ticket)this.#sessions.delete(key);
   });
  }
  return socket;
 }
});
const globalAgent=new Agent({keepAlive:true,scheduling:'lifo',timeout:5000});
const request=(input,o,cb)=>{if(typeof o==='function'){cb=o;o={}}return http.requestFor('https:',input,o,cb)};
function get(...args){const r=request(...args);r.end();return r}
class SecureServer extends http.Server {
 constructor(options,listener){
  options=require("./tls-context.ts").serverOptions(options,require("./crypto.cjs").createHash);
  super(options,listener);
  this._tls=true;
  const {ALPNProtocols,ALPNCallback}=this.options;
  if(ALPNCallback!==undefined){
   if(typeof ALPNCallback!=='function')throw Object.assign(TypeError('Expected an ALPN callback'),{code:'ERR_INVALID_ARG_TYPE'});
   if(ALPNProtocols!==undefined)throw Object.assign(TypeError('Conflicting ALPN options'),{code:'ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS'});
   this.ALPNCallback=ALPNCallback;
  }else require('./alpn.ts').convertALPNProtocols(ALPNProtocols??['http/1.1'],this);
 }
 listen(...args){
  if(this.ALPNCallback||!this.ALPNProtocols?.equals(Buffer.from('\x08http/1.1'))){
   throw Object.assign(Error('HTTPS listener only negotiates HTTP/1.1'),{code:'ENOTSUP'});
  }
  return super.listen(...args);
 }
}
const Server=require('./crypto-options.ts').callable(SecureServer);
module.exports={request,get,Agent,globalAgent,Server,createServer:(options,listener)=>new Server(options,listener)};
