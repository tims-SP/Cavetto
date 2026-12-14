// Export inventory only: names/types can exist while semantics are partial.
const crypto=require('crypto'),hooks=require('async_hooks');
const shape=(o,proto=false)=>{
 if(!o)return {};
 let keys=new Set(Object.getOwnPropertyNames(o));
 if(proto&&Object.getPrototypeOf(o)!==Object.prototype)for(const k of Object.getOwnPropertyNames(Object.getPrototypeOf(o)))keys.add(k);
 return Object.fromEntries([...keys].filter(k=>k!=='constructor'&&!k.startsWith('_')).sort().map(k=>{
  try{return [k,typeof o[k]]}catch{return [k,'accessor']}
 }));
};
const modules={crypto:shape(crypto),async_hooks:shape(hooks),'webcrypto.subtle':shape(crypto.webcrypto?.subtle,true),'AsyncLocalStorage.prototype':shape(hooks.AsyncLocalStorage?.prototype),'AsyncResource.prototype':shape(hooks.AsyncResource?.prototype)};
const result={status:'PASS',modules};
if(typeof cavettoEmit==='function')cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify(result)],['insert',1,2,null]]));else console.log('result='+JSON.stringify(result));
