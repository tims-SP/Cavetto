const {taskAsync}=require('./bridge.cjs');
const {AsyncResource}=require('./async-context.cjs');
const {isIP}=require('./net-address.ts');
const {received}=require('./argument-errors.ts');
const {inspect}=require('util');
const orders=['verbatim','ipv4first','ipv6first'];
let order='verbatim',warned=false;
const invalid=(message,code='ERR_INVALID_ARG_TYPE')=>Object.assign(TypeError(message),{code});
const badValue=(k,v)=>invalid("The argument '"+k+"' is invalid. Received "+inspect(v),'ERR_INVALID_ARG_VALUE');
const uv=Object.freeze({UV_ENOENT:-2,UV_ENOMEM:-12,UV_EACCES:-13,UV_EINVAL:-22});
const binding={
 DNS_ORDER_VERBATIM:0,DNS_ORDER_IPV4_FIRST:1,DNS_ORDER_IPV6_FIRST:2,
 getaddrinfo(req,host,family,hints,ordering){
  taskAsync('dns.lookup',[host,family,hints]).then(rows=>{
   if(ordering===1)rows.sort((a,b)=>a.family-b.family);
   if(ordering===2)rows.sort((a,b)=>b.family-a.family);
   req.resolve(rows);
  },req.reject);
  return 0;
 },
 getnameinfo(req,ip,port){
  taskAsync('dns.lookupService',[ip,port]).then(req.resolve,req.reject);
  return 0;
 }
};
function callbackScope(cb){
 let resource;
 return {
  init(type){resource=new AsyncResource(type)},
  invoke(...args){
   if(!resource)return cb(...args);
   try{return resource.runInAsyncScope(cb,undefined,...args)}
   finally{resource.emitDestroy()}
  }
 };
}
function request(syscall,hostname,scope,...params){
 const req=Promise.withResolvers();
 const status=binding[syscall](req,hostname,...params);
 if(status){
  const code=Object.keys(uv).find(k=>uv[k]===status)?.slice(3)??'UNKNOWN';
  throw Object.assign(Error(syscall+' '+code+' '+hostname),{code,syscall,hostname,errno:status});
 }
 try {
  scope?.init(syscall==='getaddrinfo'?'GETADDRINFOREQWRAP':'GETNAMEINFOREQWRAP');
 } catch (error) {
  req.promise.catch(()=>{});
  throw error;
 }
 return req.promise;
}
function options(host,o){
 if(host&&typeof host!=='string')throw invalid('The "hostname" argument must be of type string. Received '+received(host));
 if(host&&host.includes('\0'))throw invalid("The argument 'hostname' must be a string without null bytes. Received "+inspect(host),'ERR_INVALID_ARG_VALUE');
 if(typeof o==='number')o={family:o};
 if(o==null)o={};
 if(typeof o!=='object')throw invalid('Invalid lookup options');
 let {family,hints,all,verbatim,order:chosen}=o;
 family??=0;
 hints??=0;
 all??=false;
 verbatim??=undefined;
 chosen??=undefined;
 if(family==='IPv4')family=4;
 if(family==='IPv6')family=6;
 if(![0,4,6].includes(family))throw invalid("The property 'options.family' must be one of: 0, 4, 6. Received "+inspect(family),'ERR_INVALID_ARG_VALUE');
 if(typeof hints!=='number')throw invalid('Expected numeric hints');
 if(!Number.isInteger(hints)||hints<0||hints>56||(hints&~56))throw badValue('hints',hints);
 if(typeof all!=='boolean'||(verbatim!==undefined&&typeof verbatim!=='boolean'))throw invalid('Expected boolean lookup option');
 if(chosen===undefined)chosen=verbatim===undefined?order:verbatim?'verbatim':'ipv4first';
 if(!orders.includes(chosen))throw badValue('options.order',chosen);
 return {family,hints,all,ordering:orders.indexOf(chosen)};
}
async function resolve(host,{family,hints,all,ordering},scope){
 if(!host){
  if(!warned){
   warned=true;
   process.emitWarning('The provided hostname "'+host+'" is not a valid hostname, and is supported in the dns module solely for compatibility.','DeprecationWarning','DEP0118');
  }
  return all?[]:{address:null,family:family||4};
 }
 const ip=isIP(host);
 const rows=ip?[{address:host,family:ip}]:await request('getaddrinfo',host,scope,family,hints,ordering);
 return all?rows:rows[0];
}
function lookupPromise(host,o){return resolve(host,options(host,o))}
function lookup(host,o,cb){
 if(typeof o==='function'){cb=o;o=undefined}
 const opts=options(host,o);
 if(typeof cb!=='function')throw invalid('callback required');
 const scope=callbackScope(cb);
 resolve(host,opts,scope).then(v=>Array.isArray(v)?scope.invoke(null,v):scope.invoke(null,v.address,v.family),scope.invoke);
}
function service(ip,port,scope){
 if(!isIP(ip))throw badValue('address',ip);
 if(typeof port==='string'&&port.trim())port=Number(port);
 if(!Number.isInteger(port)||port<0||port>65535)throw badValue('port',port);
 return request('getnameinfo',ip,scope,port);
}
function lookupService(ip,port,cb){
 if(typeof cb!=='function')throw invalid('callback required');
 const scope=callbackScope(cb);
 service(ip,port,scope).then(v=>scope.invoke(null,v.hostname,v.service),scope.invoke);
}
function setDefaultResultOrder(s){if(!['verbatim','ipv4first','ipv6first'].includes(s))throw Object.assign(TypeError('invalid order'),{code:'ERR_INVALID_ARG_VALUE'});order=s}
// Node public error-name constants are pure values and shared by both exports.
const codes=Object.fromEntries('NODATA FORMERR SERVFAIL NOTFOUND NOTIMP REFUSED BADQUERY BADNAME BADFAMILY BADRESP CONNREFUSED TIMEOUT EOF FILE NOMEM DESTRUCTION BADSTR BADFLAGS NONAME BADHINTS NOTINITIALIZED LOADIPHLPAPI ADDRGETNETWORKPARAMS CANCELLED'.split(' ').map(k=>[k,k==='EOF'?k:'E'+k]));
const api={...codes,ADDRCONFIG:32,V4MAPPED:8,ALL:16,lookup,lookupService,promises:{...codes,lookup:lookupPromise,lookupService:async(ip,port)=>service(ip,port),setDefaultResultOrder,getDefaultResultOrder:()=>order},setDefaultResultOrder,getDefaultResultOrder:()=>order};
Object.defineProperty(api,Symbol.for('cavetto.dns.bindings'),{value:Object.freeze({uv,cares_wrap:binding})});
require('./dns-resolver.cjs')(api);
module.exports=api;
