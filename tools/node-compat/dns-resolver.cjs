// Spec: docs/specs/node-compat.md
// DNS wire queries use the same host-authorized datagram transport as dgram.
// No system nameservers or new network grants are inferred from setServers.
const packet = require('dns-packet');
const {createSocket} = require('./dgram.ts');
const {isIP,SocketAddress} = require('./net-address.ts');
const {received} = require('./argument-errors.ts');
const {randomBytes} = require('./crypto.cjs');
const {AsyncResource} = require('./async-context.cjs');
const wireQueries = new WeakMap();
function queryCallback(promise, req) {
  const handle = wireQueries.get(promise);
  let resource;
  if (handle) {
    wireQueries.delete(promise);
    try {
      resource = new AsyncResource('QUERYWRAP');
    } catch (error) {
      promise.catch(()=>{});
      try { handle.cancel?.(); } catch { /* Preserve the hook exception. */ }
      throw error;
    }
  }
  req.oncomplete=(...args)=>req.callback(...args);
  const invoke = (...args) => {
    if (!resource) return req.oncomplete(...args);
    try { return resource.runInAsyncScope(req.oncomplete,req,...args); }
    finally { resource.emitDestroy(); }
  };
  promise.then(v=>invoke(null,v),e=>invoke(e));
  return req;
}
const invalid = (name, expected, value) => Object.assign(new TypeError(
  'The "' + name + (name.includes('.') ? '" property' : '" argument') + ' must be ' + expected + '. Received ' + received(value)),
  {code:'ERR_INVALID_ARG_TYPE'});
const queryError = (code, syscall, hostname) => Object.assign(
  new Error(syscall+' '+code+' '+hostname), {code,errno:code,syscall,hostname});
function checkText(value,key) {
  if (typeof value !== 'string') throw invalid(key,'of type string',value);
  if (value.includes('\0')) throw Object.assign(new TypeError(
    "The argument '"+key+"' must be a string without null bytes. Received "+require('util').inspect(value)),
    {code:'ERR_INVALID_ARG_VALUE'});
}
function canonical(address,family) {
  if (isIP(address)!==family) {
    throw Object.assign(new TypeError('Invalid IP address: '+address),{code:'ERR_INVALID_IP_ADDRESS'});
  }
  return new SocketAddress({address,family:'ipv'+family}).address;
}
function endpoint(input, index) {
  if (typeof input !== 'string') throw invalid('servers['+index+']','of type string',input);
  const match = /^\[([^\]]+)\](?::(\d+))?$|^([^:]+):(\d+)$/.exec(input);
  const address = match ? match[1] ?? match[3] : input;
  const port = Number(match?.[2] ?? match?.[4] ?? 53);
  const family = isIP(address);
  if (!family || !Number.isInteger(port) || port < 1 || port > 65535) {
    throw Object.assign(new TypeError('Invalid IP address: '+input), {code:'ERR_INVALID_IP_ADDRESS'});
  }
  return {address:canonical(address,family),port,family};
}
function records(answer, type, options) {
  const out = [];
  for (const rr of answer.answers) {
    if (type !== 'ANY' && type !== rr.type) continue;
    const {data,ttl} = rr;
    switch (rr.type) {
      case 'A': case 'AAAA':
        out.push(type === 'ANY' ? {type:rr.type,address:data,ttl} :
          options?.ttl ? {address:data,ttl} : data);
        break;
      case 'SRV':
        out.push({...(type==='ANY'?{type:'SRV'}:{}),name:data.target,
          port:data.port,priority:data.priority,weight:data.weight});
        break;
      case 'PTR': case 'NS': case 'CNAME':
        out.push(type === 'ANY' ? {type:rr.type,value:data} : data);
        break;
      case 'TXT': {
        const entries=data.map(x=>x.toString());
        out.push(type==='ANY'?{type:'TXT',entries}:entries);
        break;
      }
      case 'SOA':
        out.push({...(type==='ANY'?{type:'SOA'}:{}),nsname:data.mname,hostmaster:data.rname,
          serial:data.serial,refresh:data.refresh,retry:data.retry,expire:data.expire,minttl:data.minimum});
        break;
      case 'CAA':
        out.push({...(type==='ANY'?{type:'CAA'}:{}),critical:data.flags,[data.tag]:data.value});
        break;
      case 'NAPTR':
        out.push({...(type==='ANY'?{type:'NAPTR'}:{}),order:data.order,preference:data.preference,
          flags:data.flags,service:data.services,regexp:data.regexp,replacement:data.replacement});
        break;
      case 'TLSA':
        out.push({...(type==='ANY'?{type:'TLSA'}:{}),certUsage:data.usage,selector:data.selector,
          match:data.matchingType,data:Uint8Array.from(data.certificate).buffer});
        break;
      case 'MX':
        out.push({...(type==='ANY'?{type:'MX'}:{}),...data});
        break;
    }
  }
  return out;
}
const bindingFor=(type,reverse)=>reverse?'getHostByAddr':'query'+type[0]+type.slice(1).toLowerCase();
function resolverOption(options, name, fallback, min, max) {
  // Each option is validated from a fresh snapshot, in constructor order.
  const {[name]: value = fallback} = {...options};
  const key = 'options.' + name;
  if (typeof value !== 'number') throw invalid(key, 'of type number', value);
  if (!Number.isInteger(value) || value < min || value > max) {
    const expected = Number.isInteger(value) ? '>= ' + min + ' && <= ' + max : 'an integer';
    throw Object.assign(new RangeError('The value of "' + key + '" is out of range. It must be ' +
      expected + '. Received ' + value), {code:'ERR_OUT_OF_RANGE'});
  }
  return value + 0;
}
let queryRecords;
class BaseResolver {
  static { queryRecords=(resolver,...args)=>resolver.#query(...args); }
  #servers = [];
  #local = {};
  #pending = new Set();
  #timeout;
  #tries;
  constructor(options = undefined) {
    const timeout = resolverOption(options, 'timeout', -1, -1, 2147483647);
    this.#tries = resolverOption(options, 'tries', 4, 1, 2147483647);
    const max = resolverOption(options, 'maxTimeout', 0, 0, 4294967295);
    const delay = timeout === -1 ? 1000 : timeout;
    this.#timeout = max ? Math.min(max, delay) : delay;
  }
  setLocalAddress(ipv4,ipv6) {
    checkText(ipv4,'ipv4');
    if (ipv6!==undefined) checkText(ipv6,'ipv6');
    this.#local = {4:canonical(ipv4,4),6:ipv6===undefined ? undefined : canonical(ipv6,6)};
  }
  setServers(list) {
    if (!Array.isArray(list)) throw invalid('servers','an instance of Array',list);
    const servers = [];
    Array.prototype.forEach.call(list, value => servers.push(endpoint(value)));
    // Reading a server entry can start a query on the current endpoints.
    if (this.#pending.size) throw Object.assign(new Error('Resolver busy'),{code:'ERR_DNS_SET_SERVERS_FAILED'});
    this.#servers = servers;
  }
  getServers() {
    return this.#servers.map(({address,port,family})=>port===53?address:
      (family===6?'['+address+']':address)+':'+port);
  }
  cancel() { for (const cancel of [...this.#pending]) cancel(); }
  #query(hostname, type, options, reverse=false) {
    const syscall=bindingFor(type,reverse);
    const fail=code=>queryError(code,syscall,hostname);
    let name=hostname.replace(/\.$/,'');
    if (reverse) {
      if (!isIP(hostname)) throw fail('EINVAL');
      name=reverseName(hostname);
    }
    if (!name || name.length>253 || name.split('.').some(s=>!s||s.length>63)) {
      return Promise.reject(fail('EBADNAME'));
    }
    const servers=this.#servers;
    if (!servers.length) return Promise.reject(fail('ENOTFOUND'));
    // Keep retries on the source policy selected for the original query.
    const local=this.#local;
    const handle = {cancel:undefined};
    const promise = new Promise((resolve,reject)=>{
      let done=false, socket, timer, attempt=0;
      const cancel=()=>finish(fail('ECANCELLED'));
      handle.cancel=cancel;
      const cleanup=()=>{
        clearTimeout(timer);
        const old=socket;
        socket=undefined;
        if (old) { try { old.close(); } catch {} }
      };
      const finish=(error, value)=>{
        if (done) return;
        done=true;
        handle.cancel=undefined;
        this.#pending.delete(cancel);
        cleanup();
        if (error) reject(error); else resolve(value);
      };
      this.#pending.add(cancel);
      const send=()=>{
        if(done)return;
        const {family,address,port}=servers[attempt++ % servers.length];
        try {
          const id=randomBytes(2).readUInt16BE();
          const body=packet.encode({id,type:'query',flags:packet.RECURSION_DESIRED,questions:[{name,type}]});
          const current=socket=createSocket('udp'+family);
          if(done){cleanup();return;}
          current.on('error',e=>{if(socket===current)finish(e)});
          current.on('message',(data,from)=>{
            if (current!==socket || from.address!==address || from.port!==port) return;
            let msg;
            try { msg=packet.decode(data); } catch { return; }
            const q=msg.questions[0];
            if(msg.type!=='response'||msg.id!==id||msg.questions.length!==1||
              q.type!==type||q.name.toLowerCase()!==name.toLowerCase())return;
            if (msg.rcode!=='NOERROR') return finish(fail(msg.rcode==='NXDOMAIN'?'ENOTFOUND':'E'+msg.rcode));
            if(msg.flag_tc)return finish(fail('EBADRESP'));
            const result=records(msg,type,options);
            finish(result.length?null:fail('ENODATA'),type==='SOA'?result[0]:result);
          });
          // The DNS server selects the UDP family, independently of rrtype.
          // Both explicit and implicit binds go through the same host gate.
          if(done)return;
          if (local[family]!==undefined) current.bind(0,local[family]);
          if(done)return;
          current.send(body,port,address);
          if(done)return;
          timer=setTimeout(()=>{
            if(current!==socket)return;
            cleanup();
            if(attempt>=this.#tries)finish(fail('ETIMEOUT'));else send();
          },this.#timeout);
          if(done)cleanup();
        } catch(e) { finish(e); }
      };
      send();
    });
    wireQueries.set(promise,handle);
    return promise;
  }
}
function reverseName(address) {
  if(isIP(address)===4)return address.split('.').reverse().join('.')+'.in-addr.arpa';
  const normalized=new URL('http://['+address+']/').hostname.slice(1,-1);
  const [left,right]=normalized.split('::');
  const a=left?left.split(':'):[],b=right?right.split(':'):[];
  return [...a,...Array(8-a.length-b.length).fill('0'),...b]
    .map(x=>x.padStart(4,'0')).join('').split('').reverse().join('.')+'.ip6.arpa';
}
module.exports=function install(dns) {
  class Resolver extends BaseResolver {}
  class PromiseResolver extends BaseResolver {}
  const types={reverse:'PTR',resolveAny:'ANY',resolveSrv:'SRV',resolve4:'A',resolve6:'AAAA',
    resolveCaa:'CAA',resolveNaptr:'NAPTR',resolveSoa:'SOA',resolveTlsa:'TLSA',
    resolveCname:'CNAME',resolveNs:'NS',resolvePtr:'PTR',resolveMx:'MX',resolveTxt:'TXT'};
  const callbacks=new Map(), promises=new Map();
  for(const [method,type] of Object.entries(types)){
    const reverse=method==='reverse',bindingName=bindingFor(type,reverse);
    const query=function(name,options){
      checkText(name,'name');
      const ttl=!!options?.ttl;
      try { return queryRecords(this,name,type,{ttl},reverse); }
      catch (error) { return Promise.reject(error); }
    };
    const callback=function(name,cb){
      const options=arguments.length>2?cb:undefined;
      if(arguments.length>2)cb=arguments[2];
      checkText(name,'name');
      if(typeof cb!=='function')throw invalid('callback','of type function',cb);
      const ttl=!!options?.ttl;
      return queryCallback(queryRecords(this,name,type,{ttl},reverse),{hostname:name,callback:cb,bindingName,ttl});
    };
    Object.defineProperty(callback,'name',{value:bindingName});
    Object.defineProperty(query,'name',{value:bindingName});
    Resolver.prototype[method]=callback;
    PromiseResolver.prototype[method]=query;
    if(!reverse){callbacks.set(type,callback);promises.set(type,query)}
  }
  function recordQuery(table,rrtype){
    if(typeof rrtype!=='string')throw invalid('rrtype','of type string',rrtype);
    const fn=table.get(rrtype);
    if(!fn)throw Object.assign(new TypeError("The argument 'rrtype' is invalid. Received "+require('util').inspect(rrtype)),
      {code:'ERR_INVALID_ARG_VALUE'});
    return fn;
  }
  Resolver.prototype.resolve=function resolve(name,rrtype,cb){
    if(typeof rrtype==='function'){cb=rrtype;rrtype='A'}
    return recordQuery(callbacks,rrtype).call(this,name,cb);
  };
  PromiseResolver.prototype.resolve=function resolve(name,rrtype){
    return recordQuery(promises,rrtype===undefined?'A':rrtype).call(this,name);
  };
  dns.Resolver=Resolver;
  dns.promises.Resolver=PromiseResolver;
  function bindDefault(shared){
    for(const key of ['getServers','resolve',...Object.keys(types)]){
      dns[key]=Resolver.prototype[key].bind(shared);
      dns.promises[key]=PromiseResolver.prototype[key].bind(shared);
    }
  }
  dns.setServers=dns.promises.setServers=function setServers(servers){
    // Existing calls keep their original channel, including pending retries.
    // Publish the replacement to both APIs only after full validation.
    const shared=new BaseResolver();
    shared.setServers(servers);
    bindDefault(shared);
  };
  bindDefault(new BaseResolver());
};
