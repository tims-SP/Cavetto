const http=require('./http.cjs');
const {checkServerIdentity}=require('./tls-identity.ts');
const isolated=Symbol('per-request TLS identity check');
let nextCheck=0;
const customCheck=check=>check!==undefined&&check!==checkServerIdentity;
const Agent=require('./crypto-options.ts').callable(class Agent extends http.Agent{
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
  const name=super.getName(o)+':'+require('./http-agent.cjs').tlsName(o);
  return o[isolated]?name+':check:'+o[isolated]:name;
 }
 _free(socket,options){
  if(options[isolated])return socket.destroy();
  return super._free(socket,options);
 }
 createConnection(options,cb){
  const target={...options,host:options._resolvedHost||options.host};
  if(customCheck(target.checkServerIdentity))delete target.session;
  return require('./tls.cjs').connect(target,cb);
 }
});
const globalAgent=new Agent();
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
