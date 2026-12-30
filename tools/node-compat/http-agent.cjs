// Spec: docs/specs/node-compat.md
// A pool is local to one application realm. Never reuse a socket across a
// proxy route, destination, client identity or TLS policy boundary.
const {EventEmitter}=require('events');
const {Buffer}=require('buffer');
const {route,proxyConfig}=require('./http-proxy.ts');
const {callable}=require('./crypto-options.ts');
const net=require('./net.cjs');
const {idle}=require('./http-symbols.ts');
const objects=new WeakMap();
let serial=0;

function sequence(items,encode){
  return 'a'+items.length+Array.from(items,item=>{
    const encoded=encode(item);
    return ':'+encoded.length+':'+encoded;
  }).join('');
}
function option(value){
  if(value===undefined)return '';
  if(value===null)return 'n';
  if(Array.isArray(value))return sequence(value,option);
  if(ArrayBuffer.isView(value)){
    const bytes=Buffer.from(value.buffer,value.byteOffset,value.byteLength);
    return 'v'+bytes.length+':'+bytes.toString('base64');
  }
  const type=typeof value;
  if(type==='object'||type==='function'){
    if(!objects.has(value))objects.set(value,++serial);
    return 'o'+objects.get(value);
  }
  const text=String(value);
  return type[0]+text.length+':'+text;
}
function material(value,password,field){
  if(!value)return '';
  if(!Array.isArray(value))return option(value)+':'+option(password);
  return sequence(value,item=>{
    const get=(key,fallback)=>{
      if(!item||typeof item!=='object'||ArrayBuffer.isView(item))return fallback;
      return field==='buf'?item[key]||fallback:item[key]===undefined?fallback:item[key];
    };
    return option(get(field,item))+':'+option(get('passphrase',password));
  });
}
function tlsName(o){
  const present=v=>v?option(v):'';
  return [present(o.ca),present(o.cert),o.clientCertEngine,o.ciphers,
    material(o.key,o.passphrase,'pem'),material(o.pfx,o.passphrase,'buf'),
    o.rejectUnauthorized,o.servername!==o.host?o.servername:'',o.minVersion,o.maxVersion,o.secureProtocol,
    present(o.crl),o.honorCipherOrder,o.ecdhCurve,o.dhparam,o.secureOptions,o.sessionIdContext,
    o.sigalgs?JSON.stringify(o.sigalgs):'',o.privateKeyIdentifier,o.privateKeyEngine,
    present(o.secureContext),option(o.allowPartialTrustChain),present(o.ALPNProtocols),
    present(o.certificateCompression),option(o.minDHSize),present(o.pskCallback),
    option(o.requestOCSP),present(o.session)].join(':');
}
function remove(table,key,item){
  const list=table[key];
  if(!list)return;
  const index=list.indexOf(item);
  if(index!==-1)list.splice(index,1);
  if(!list.length)delete table[key];
}
class Agent extends EventEmitter {
  static defaultMaxSockets=Infinity;
  constructor(options={},protocol='http:'){
    super();
    this.options=Object.assign(Object.create(null),{noDelay:true},options,{path:null});
    this.protocol=protocol;
    this.defaultPort=protocol==='https:'?443:80;
    this.keepAlive=!!options.keepAlive;
    this.keepAliveMsecs=options.keepAliveMsecs||1000;
    this.maxSockets=options.maxSockets||Agent.defaultMaxSockets;
    this.maxTotalSockets=options.maxTotalSockets??Infinity;
    if(typeof this.maxTotalSockets!=='number'){
      throw require('./module-errors.ts').invalidType('maxTotalSockets','number',this.maxTotalSockets);
    }
    if(!(this.maxTotalSockets>=1)){
      throw Object.assign(RangeError('The value of "maxTotalSockets" is out of range. It must be >= 1. Received '+this.maxTotalSockets),
        {code:'ERR_OUT_OF_RANGE'});
    }
    this.maxFreeSockets=options.maxFreeSockets||256;
    this.totalSocketCount=0;
    this.scheduling=options.scheduling??'lifo';
    if(!['fifo','lifo'].includes(this.scheduling))throw Object.assign(
      TypeError("The argument 'scheduling' must be one of: 'fifo', 'lifo'. Received '"+this.scheduling+"'"),
      {code:'ERR_INVALID_ARG_VALUE'});
    const buffer=options.agentKeepAliveTimeoutBuffer;
    this.agentKeepAliveTimeoutBuffer=Number.isFinite(buffer)&&buffer>=0?buffer:1000;
    this.sockets=Object.create(null);
    this.freeSockets=Object.create(null);
    this.requests=Object.create(null);
    this[route]=proxyConfig(options.proxyEnv,protocol);
    this.on('free',(socket,options)=>this._free(socket,options));
  }
  #keys=new WeakMap();
  #queued=new WeakMap();
  #opening=new Map();
  #replacing=new Map();
  #candidate(name){
    if(!this.#hasCapacity(name)||!this.#waiting(name))return;
    const pending=this.#replacing.get(name);
    if(!pending)return this.requests[name][0];
    let live=0;
    let candidate;
    for(const req of this.requests[name]){
      if(req.destroyed)continue;
      live++;
      if(!candidate&&!pending.has(this.#queued.get(req)))candidate=req;
      if(live>pending.size&&candidate)return candidate;
    }
  }
  #readyKey(){
    return Object.keys(this.requests).find(key=>this.#candidate(key));
  }
  #releaseIdle(){
    if(this.totalSocketCount<this.maxTotalSockets)return;
    const key=this.#readyKey();
    if(key===undefined)return;
    for(const name of Object.keys(this.freeSockets)){
      if(name===key||this.#waiting(name))continue;
      const socket=this.freeSockets[name]?.[0];
      if(!socket)continue;
      if(!socket.destroyed)socket.destroy();
      return;
    }
  }
  #hasCapacity(name){
    return (this.sockets[name]?.length||0)+(this.#opening.get(name)||0)<this.maxSockets;
  }
  #dequeue(name,request){
    const record=this.#queued.get(request);
    if(record){
      request.removeListener('close',record.cancel);
      this.#queued.delete(request);
    }
    remove(this.requests,name,request);
  }
  #waiting(name){
    // destroy() marks a request synchronously. Its close event runs later,
    // possibly after a release or a replacement dial in this same turn.
    const queue=this.requests[name];
    while(queue?.[0]?.destroyed)this.#dequeue(name,queue[0]);
    return queue?.[0];
  }
  getName(o={}){
    let name=[o.host||'localhost',o.port||'',o.localAddress||''].join(':');
    if(o.family===4||o.family===6)name+=':'+o.family;
    if(o.socketPath)name+=':'+o.socketPath;
    if(o.localPort!==undefined&&o.localPort!==0)name+=':source:'+option(o.localPort);
    return name;
  }
  createConnection(options,callback){
    const host=options._resolvedHost||options.host;
    const local=host==='localhost'&&!options.lookup;
    return net.createConnection({...options,host:local?(options.family===6?'::1':'127.0.0.1'):host},callback);
  }
  keepSocketAlive(socket){
    socket.setKeepAlive(true,this.keepAliveMsecs);
    socket.unref();
    let timeout=this.options.timeout||0;
    const hint=/^timeout=(\d+)/i.exec(socket._httpMessage?.res?.headers?.['keep-alive']||'');
    if(hint){
      const margin=Number(hint[1])*1000-this.agentKeepAliveTimeoutBuffer;
      if(margin<=0)return false;
      if(timeout>margin)timeout=margin;
    }
    // The preceding request may already have fired its one-shot timeout.
    if(timeout||socket.timeout!==timeout)socket.setTimeout(timeout);
    return true;
  }
  reuseSocket(socket,request){
    socket[idle]?.();
    socket.ref();
    // Idle time and server keep-alive hints belong to the previous request.
    if(socket.timeout||this.options.timeout)socket.setTimeout(this.options.timeout||0);
    request.reusedSocket=true;
  }
  addRequest(req,options,port,localAddress){
    if(typeof options==='string')options={host:options,port,localAddress};
    const o={host:req.host,port:req.port,...this.options,...options};
    if(o.path===null)delete o.path;
    const name=this.getName(o);
    this.#keys.set(o,name);
    const pool=this.freeSockets[name];
    while(pool?.length){
      const socket=this.scheduling==='fifo'?pool.shift():pool.pop();
      if(!pool.length)delete this.freeSockets[name];
      if(socket.destroyed)continue;
      if(!socket.writable){socket.destroy();continue}
      if(o.highWaterMark!=null&&socket.writableHighWaterMark!==o.highWaterMark&&socket._writableState){
        socket._writableState.highWaterMark=o.highWaterMark;
      }
      this.reuseSocket(socket,req);
      (this.sockets[name]??=[]).push(socket);
      req.onSocket(socket);
      return;
    }
    const available=this.totalSocketCount<this.maxTotalSockets;
    const prior=available?this.#readyKey():undefined;
    if(available&&prior===undefined&&this.#hasCapacity(name)&&!this.#waiting(name)){
      this.createSocket(req,o,(err,socket)=>req.onSocket(socket,err));
    }else{
      (this.requests[name]??=[]).push(req);
      const cancel=()=>{
        this.#dequeue(name,req);
        if(this.totalSocketCount<this.maxTotalSockets)process.nextTick(()=>this.#replace(name));
      };
      this.#queued.set(req,{options:o,cancel});
      req.once('close',cancel);
      if(available){
        if(prior!==undefined||this.#hasCapacity(name))process.nextTick(()=>this.#replace(prior));
      }else{
        this.#releaseIdle();
      }
    }
  }
  createSocket(req,options,cb){
    const key=this.#keys.get(options)??this.getName(options);
    this.#keys.set(options,key);
    // Custom agents can finish a dial asynchronously. Reserve the slot
    // until completion so further requests obey both socket limits.
    this.totalSocketCount++;
    this.#opening.set(key,(this.#opening.get(key)||0)+1);
    let called=false;
    const done=(err,socket)=>{
      if(called)return;
      called=true;
      const remaining=this.#opening.get(key)-1;
      if(remaining)this.#opening.set(key,remaining);else this.#opening.delete(key);
      if(err){
        this.totalSocketCount--;
        // A synchronous dial failure must not recurse through a long queue.
        process.nextTick(()=>this.#replace());
        return cb(err);
      }
      (this.sockets[key]??=[]).push(socket);
      const free=()=>this.emit('free',socket,options);
      const timeout=()=>{if(socket[idle])socket.destroy()};
      const detach=()=>{
        socket[idle]?.();
        socket.removeListener('agentRemove',detach);
        socket.removeListener('close',detach);
        socket.removeListener('timeout',timeout);
        socket.removeListener('free',free);
        this.totalSocketCount--;
        this.removeSocket(socket,options);
      };
      socket.once('close',detach);
      socket.once('agentRemove',detach);
      socket.on('timeout',timeout);
      socket.on('free',free);
      cb(null,socket);
    };
    if(this.keepAlive){
      options.keepAlive=true;
      options.keepAliveInitialDelay=this.keepAliveMsecs;
    }
    try{
      const socket=this.createConnection(options,done);
      if(socket)done(null,socket);
    }catch(err){
      if(called)throw err;
      done(err);
    }
  }
  _free(socket,options,allowIdle=true){
    const name=this.getName(options);
    // Default roots or mutable credential buffers may have changed since
    // dispatch. Retire the socket under its original bookkeeping key.
    if(this.#keys.get(options)!==name||!socket.writable||socket.destroyed)return socket.destroy();
    remove(this.sockets,name,socket);
    const waiting=this.#waiting(name);
    if(waiting){
      if(this.getName(this.#queued.get(waiting).options)!==name)return socket.destroy();
      this.#dequeue(name,waiting);
      socket._httpMessage=null;
      if(socket.timeout||this.options.timeout)socket.setTimeout(this.options.timeout||0);
      (this.sockets[name]??=[]).push(socket);
      waiting.onSocket(socket);
      return;
    }
    if(!allowIdle||!this.keepAlive||(this.totalSocketCount>=this.maxTotalSockets&&this.#readyKey()!==undefined)||
       (this.sockets[name]?.length||0)+(this.freeSockets[name]?.length||0)+1>this.maxSockets||
       (this.freeSockets[name]?.length||0)>=this.maxFreeSockets||
       this.totalSocketCount>this.maxTotalSockets||!this.keepSocketAlive(socket))return socket.destroy();
    socket._httpMessage=null;
    const discard=()=>socket.destroy();
    // Native sockets reject unexpected idle bytes at host delivery, before
    // any data can reach the next request. Keep guards on custom streams.
    const guards=socket instanceof net.Socket?['error']:['data','error','timeout','end'];
    for(const event of guards)socket.once(event,discard);
    socket[idle]=()=>{
      for(const event of guards)socket.removeListener(event,discard);
      delete socket[idle];
    };
    (this.freeSockets[name]??=[]).push(socket);
  }
  removeSocket(socket,options){
    const name=this.#keys.get(options)??this.getName(options);
    remove(this.sockets,name,socket);
    remove(this.freeSockets,name,socket);
    this.#replace(name);
  }
  #replace(name){
    if(this.totalSocketCount>=this.maxTotalSockets)return;
    const key=name!==undefined&&this.#candidate(name)?name:this.#readyKey();
    if(key===undefined)return;
    const next=this.#candidate(key);
    const record=this.#queued.get(next);
    const {options:o}=record;
    if(this.getName(o)!==key){
      this.#dequeue(key,next);
      this.addRequest(next,o);
      // A changed policy may enqueue this waiter behind a full pool or
      // take an idle connection. Reconsider the released slot in either
      // case without recursing through a run of changed credentials.
      if(this.totalSocketCount<this.maxTotalSockets)process.nextTick(()=>this.#replace(key));
      return;
    }
    // A replacement connection goes through the same free event as an
    // existing socket. If the request is cancelled, use the next waiter.
    let pending=this.#replacing.get(key);
    if(!pending)this.#replacing.set(key,pending=new Set());
    pending.add(record);
    this.createSocket(next,o,(err,replacement)=>{
      pending.delete(record);
      if(!pending.size)this.#replacing.delete(key);
      if(err){
        // Ignore failed dials for an already served or requeued request.
        if(this.#queued.get(next)===record){
          this.#dequeue(key,next);
          if(!next.destroyed)next.onSocket(null,err);
        }
      }else replacement.emit('free');
    });
    this.#releaseIdle();
  }
  destroy(){
    for(const table of [this.sockets,this.freeSockets]){
      for(const group of Object.values(table))for(const socket of group.slice())socket.destroy();
    }
  }
}
module.exports={Agent:callable(Agent),tlsName};
