const {Duplex}=require('stream');
const {Buffer}=require('buffer');
const b=require('./bridge.cjs'),timers=require('./timers.cjs'),context=require('./async-context.cjs');
function error(reason){let e=new Error(reason);e.code=String(reason).startsWith('EACCES')?'EACCES':'ECONNRESET';return e}
class Socket extends Duplex{
 constructor(opts={}){super({allowHalfOpen:!!opts.allowHalfOpen,autoDestroy:true});this._scope=context.snapshot();this._id=null;this.connecting=false;this.pending=true;this._wantRead=false;this._writes=new Map();this._timeout=null;this._timeoutMs=0}
 connect(port,host,cb){let o;if(typeof port==='object'){o=port;cb=typeof host==='function'?host:cb}else{o={port,host:typeof host==='string'?host:undefined};cb=typeof host==='function'?host:cb}
 if(cb)this.once('connect',cb);this._scope=context.snapshot();this.connecting=true;this.remoteAddress=o.host||'127.0.0.1';this.remotePort=Number(o.port);
 try{this._id=b.rpc('connect',this.remoteAddress,this.remotePort,null,false);b.sockets.set(this._id,this);if(this._wantRead)this._read()}catch(e){queueMicrotask(()=>this.destroy(e))}return this}
 hostConnected(tls){this.connecting=false;this.pending=false;this._touch();if(tls){this.authorized=true;this._tlsInfo=tls;this.emit('secureConnect')}else this.emit('connect');this.emit('ready');if(this._wantRead)this._read()}
 hostData(bytes){this._touch();this.push(Buffer.from(bytes.buffer,bytes.byteOffset,bytes.byteLength))}
 hostWritten(cb){const f=this._writes.get(cb);if(f){this._writes.delete(cb);this._touch();f()}}
 hostClosed(reason){this._id=null;this.connecting=false;this.pending=false;for(const cb of this._writes.values())cb(error(reason||'socket closed'));this._writes.clear();if(reason)this.destroy(error(reason));else{this.push(null);this.destroy()}}
 _read(){this._wantRead=true;if(this._id!==null)b.rpc('command',this._id,'resume')}
 _write(chunk,enc,cb){if(this._id===null){cb(error('socket not connected'));return}const id=b.nextId();this._writes.set(id,context.bind(cb));if(!b.write(this._id,id,chunk)){this._writes.delete(id);cb(error('EACCES: write rejected or queue full'))}}
 _final(cb){if(this._id!==null)b.rpc('command',this._id,'end');cb()}
 _destroy(err,cb){if(this._id!==null){const id=this._id;this._id=null;b.sockets.delete(id);b.rpc('command',id,'close')}if(this._timeout)timers.clearTimeout(this._timeout);for(const f of this._writes.values())f(err||error('socket destroyed'));this._writes.clear();cb(err)}
 _touch(){if(this._timeoutMs){if(this._timeout)timers.clearTimeout(this._timeout);this._timeout=timers.setTimeout(()=>this.emit('timeout'),this._timeoutMs)}}
 setTimeout(ms,cb){if(cb)this.once('timeout',cb);if(this._timeout)timers.clearTimeout(this._timeout);this._timeoutMs=ms;this._touch();return this}
 setNoDelay(){return this}setKeepAlive(){return this}ref(){return this}unref(){return this}destroySoon(){this.end();return this}address(){return {address:this.remoteAddress,port:this.remotePort,family:'IPv4'}}
}
function createConnection(...a){return new Socket().connect(...a)}
function isIPv4(s){return typeof s==='string'&&/^\d+\.\d+\.\d+\.\d+$/.test(s)&&s.split('.').every(n=>+n<=255)}
function isIPv6(s){return typeof s==='string'&&s.includes(':')&&/^[\da-fA-F:.]+$/.test(s)}
module.exports={Socket,Stream:Socket,connect:createConnection,createConnection,isIPv4,isIPv6,isIP:s=>isIPv4(s)?4:isIPv6(s)?6:0,createServer(){throw Error('ENOTSUP: server capability not installed')}};
