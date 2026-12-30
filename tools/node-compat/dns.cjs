const {taskAsync}=require('./bridge.cjs');
const {finishRequest}=require('./request-completion.ts');
const {AsyncResource}=require('./async-context.cjs');
const {isIP}=require('./net-address.ts');
const {received}=require('./argument-errors.ts');
const {inspect,promisify}=require('util');
const orders=['verbatim','ipv4first','ipv6first'];
let order='verbatim',warned=false;
const invalid=(message,code='ERR_INVALID_ARG_TYPE')=>Object.assign(TypeError(message),{code});
const badValue=(k,v)=>invalid("The argument '"+k+"' is invalid. Received "+inspect(v),'ERR_INVALID_ARG_VALUE');
const uv=Object.freeze({UV_ENOENT:-2,UV_ENOMEM:-12,UV_EACCES:-13,UV_EINVAL:-22});
const binding={
 DNS_ORDER_VERBATIM:0,DNS_ORDER_IPV4_FIRST:1,DNS_ORDER_IPV6_FIRST:2,
 getaddrinfo(req,host,family,hints,ordering){
  finishRequest(taskAsync('dns.lookup',[host,family,hints]),rows=>{
   if(ordering===1)rows.sort((a,b)=>a.family-b.family);
   if(ordering===2)rows.sort((a,b)=>b.family-a.family);
   req.oncomplete(null,rows);
  },err=>req.oncomplete(err));
  return 0;
 },
 getnameinfo(req,ip,port){
  finishRequest(taskAsync('dns.lookupService',[ip,port]),v=>req.oncomplete(null,v),err=>req.oncomplete(err));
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
function request(syscall,req,scope,...params){
 const {promise,resolve,reject}=Promise.withResolvers();
 req.oncomplete=(err,result)=>err?reject(err):resolve(result);
 const {hostname}=req;
 const status=binding[syscall](req,hostname,...params);
 if(status){
  const code=Object.keys(uv).find(k=>uv[k]===status)?.slice(3)??'UNKNOWN';
  const error=Object.assign(Error(syscall+' '+code+' '+hostname),{code,syscall,hostname,errno:status});
  return {error};
 }
 try {
  scope?.init(syscall==='getaddrinfo'?'GETADDRINFOREQWRAP':'GETNAMEINFOREQWRAP');
 } catch (error) {
  promise.catch(()=>{});
  throw error;
 }
 return {promise};
}
function type(value,name,expected){
 if(typeof value!==expected)throw invalid('The "'+name+'" '+(name.includes('.')?'property':'argument')+' must be of type '+expected+'. Received '+received(value));
}
function choice(value,name,choices){
 if(!choices.includes(value))throw invalid("The "+(name.includes('.')?'property':'argument')+" '"+name+"' must be one of: "+choices.map(x=>inspect(x)).join(', ')+'. Received '+inspect(value),'ERR_INVALID_ARG_VALUE');
}
function options(host,o,cb,argc){
 const callback=argc!==undefined;
 let family=0,hints=0,all=false,chosen=order;
 if(host)type(host,'hostname','string');
 if(host&&host.includes('\0'))throw invalid("The argument 'hostname' must be a string without null bytes. Received "+inspect(host),'ERR_INVALID_ARG_VALUE');
 if(callback&&typeof o==='function')cb=o;
 else if(typeof o==='number'){
  if(callback)type(cb,'callback','function');
  choice(o,'family',[0,4,6]);
  family=o+0;
 }else if(o!==undefined&&typeof o!=='object'){
  if(callback)type(argc===2?o:cb,'callback','function');
  throw invalid('The "options" argument must be of type integer or object. Received '+received(o));
 }else{
  if(callback)type(cb,'callback','function');
  if(o?.hints!=null){
   type(o.hints,'options.hints','number');
   hints=o.hints>>>0;
   if(hints&~56)throw badValue('hints',hints);
  }
  if(o?.family!=null){
   const label=callback?o.family:undefined;
   if(label==='IPv4')family=4;
   else if(label==='IPv6')family=6;
   else{
    choice(o.family,'options.family',[0,4,6]);
    family=o.family+0;
   }
  }
  if(o?.all!=null){
   type(o.all,'options.all','boolean');
   all=o.all;
  }
  if(o?.verbatim!=null){
   type(o.verbatim,'options.verbatim','boolean');
   chosen=o.verbatim?'verbatim':'ipv4first';
  }
  if(o?.order!=null){
   choice(o.order,'options.order',orders);
   chosen=o.order;
  }
 }
 return {family,hints,all,ordering:chosen==='ipv4first'?1:chosen==='ipv6first'?2:0,cb};
}
function localRows(host){
 if(!host){
  if(!warned){
   warned=true;
   process.emitWarning('The provided hostname "'+host+'" is not a valid hostname, and is supported in the dns module solely for compatibility.','DeprecationWarning','DEP0118');
  }
  return [];
 }
 const ip=isIP(host);
 if(ip)return [{address:host,family:ip}];
}
function first(rows,family){
 return rows[0]??{address:null,family:family===6?6:4};
}
async function resolve(host,{family,hints,all,ordering}){
 let rows=localRows(host);
 if(!rows){
  const op=request('getaddrinfo',{hostname:host,family},undefined,family,hints,ordering);
  if(op.error)throw op.error;
  rows=await op.promise;
 }
 return all?rows:first(rows,family);
}
function lookupPromise(host,o){return resolve(host,options(host,o))}
function lookup(host,o,callback){
 const {family,hints,all,ordering,cb}=options(host,o,callback,arguments.length);
 const rows=localRows(host);
 if(rows){
  if(all)process.nextTick(cb,null,rows);
  else{
   const row=first(rows,family);
   process.nextTick(cb,null,row.address,row.family);
  }
  return {};
 }
 const scope=callbackScope(cb);
 const req={hostname:host,family,callback:cb};
 const op=request('getaddrinfo',req,scope,family,hints,ordering);
 if(op.error){
  process.nextTick(cb,op.error);
  return {};
 }
 finishRequest(op.promise,result=>all?scope.invoke(null,result):scope.invoke(null,result[0].address,family||result[0].family),scope.invoke);
 return req;
}
function service(ip,port,cb,callback){
 type(ip,'address','string');
 if(!isIP(ip))throw badValue('address',ip);
 if((typeof port!=='number'&&typeof port!=='string')||String(port).trim()===''||!Number.isInteger(+port)||+port<0||+port>65535)
  throw Object.assign(RangeError('Port should be >= 0 and < 65536. Received '+received(port)+'.'),{code:'ERR_SOCKET_BAD_PORT'});
 if(callback)type(cb,'callback','function');
 const scope=callback?callbackScope(cb):undefined;
 const req={hostname:ip,port:+port+0,callback:cb};
 const op=request('getnameinfo',req,scope,req.port);
 if(!callback)return op.error?Promise.reject(op.error):op.promise;
 if(op.error)throw op.error;
 finishRequest(op.promise,v=>scope.invoke(null,v.hostname,v.service),scope.invoke);
 return req;
}
function lookupService(ip,port,cb){
 if(arguments.length!==3)throw invalid('The "address", "port", and "callback" arguments must be specified','ERR_MISSING_ARGS');
 return service(ip,port,cb,true);
}
function lookupServicePromise(ip,port){
 if(arguments.length!==2)throw invalid('The "address" and "port" arguments must be specified','ERR_MISSING_ARGS');
 return service(ip,port,undefined,false);
}
// util.promisify must keep both callback results. Using the callback API
// here also preserves its string family options and next-tick fast paths.
for(const [operation,first,second] of [[lookup,'address','family'],[lookupService,'hostname','service']]){
 Object.defineProperty(operation,promisify.custom,{configurable:true,value:(...args)=>new Promise((resolve,reject)=>{
  operation(...args,(err,value,other)=>{
   if(err)reject(err);
   else if(Array.isArray(value))resolve(value);
   else resolve({[first]:value,[second]:other});
  });
 })});
}
function setDefaultResultOrder(s){choice(s,'dnsOrder',orders);order=s}
// Node public error-name constants are pure values and shared by both exports.
const codes=Object.fromEntries('NODATA FORMERR SERVFAIL NOTFOUND NOTIMP REFUSED BADQUERY BADNAME BADFAMILY BADRESP CONNREFUSED TIMEOUT EOF FILE NOMEM DESTRUCTION BADSTR BADFLAGS NONAME BADHINTS NOTINITIALIZED LOADIPHLPAPI ADDRGETNETWORKPARAMS CANCELLED'.split(' ').map(k=>[k,k==='EOF'?k:'E'+k]));
const api={...codes,ADDRCONFIG:32,V4MAPPED:8,ALL:16,lookup,lookupService,promises:{...codes,lookup:lookupPromise,lookupService:lookupServicePromise,setDefaultResultOrder,getDefaultResultOrder:()=>order},setDefaultResultOrder,getDefaultResultOrder:()=>order};
Object.defineProperty(api,Symbol.for('cavetto.dns.bindings'),{value:Object.freeze({uv,cares_wrap:binding})});
require('./dns-resolver.cjs')(api);
module.exports=api;
