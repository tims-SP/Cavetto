const {Socket}=require('./net.cjs'),b=require('./bridge.cjs'),context=require('./async-context.cjs');
class TLSSocket extends Socket{constructor(){super({});this.encrypted=true;this.authorized=false}getPeerCertificate(){throw Error('ENOTSUP: certificate introspection')}getProtocol(){return this._tlsInfo?.protocol||null}isSessionReused(){return this._tlsInfo?.resumed===true}}
function connect(o,cb){if(typeof o==='number')o={port:o};const s=new TLSSocket();if(typeof cb==='function')s.once('secureConnect',cb);
 s._scope=context.snapshot();s.connecting=true;s.remoteAddress=o.host||o.socket?.remoteAddress||'127.0.0.1';s.remotePort=o.port||o.socket?.remotePort;
 try{if(o.rejectUnauthorized===false)throw Error('EACCES: mandatory certificate verification');
 const name=o.servername||s.remoteAddress;
 if(o.socket){const old=o.socket;s._id=old._id;old._id=null;b.sockets.set(s._id,s);if(!b.rpc('command',s._id,'upgrade',name))throw Error('TLS upgrade rejected');s.once('close',()=>old.emit('close'))}
 else{s._id=b.rpc('connect',s.remoteAddress,+s.remotePort,name,true);b.sockets.set(s._id,s)}
 }catch(e){queueMicrotask(()=>s.destroy(e))}return s}
module.exports={connect,TLSSocket,createSecureContext:o=>Object.freeze({...o}),rootCertificates:[]};
