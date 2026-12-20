const http=require('./http.cjs');
class Agent extends http.Agent{constructor(o){super(o);this.protocol='https:';this.defaultPort=443}}
const globalAgent=new Agent();
const request=(input,o,cb)=>{if(typeof o==='function'){cb=o;o={}}return http.requestFor('https:',input,{agent:globalAgent,...o},cb)};
function get(...args){const r=request(...args);r.end();return r}
class SecureServer extends http.Server {
 constructor(options,listener){
  if(options?.key||options?.cert||options?.pfx){
   const denied=()=>Object.assign(Error('TLS identity must be installed by the host'),{code:'EACCES'});
   if(options.pfx||!options.cert||!options.key)throw denied();
   const digest=v=>require('./crypto.cjs').createHash('sha256').update(v).digest('hex');
   if(!require('./bridge.cjs').rpc('tls_identity',digest(options.cert)+':'+digest(options.key)))throw denied();
   const {key,cert,...rest}=options;
   options=rest;
  }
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
