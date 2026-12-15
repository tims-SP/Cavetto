// Export shape only, not an implementation/pass-rate claim.
const modules={http:require('http'),https:require('https'),fs:require('fs'),'fs/promises':require('fs/promises'),dns:require('dns'),'dns/promises':require('dns/promises'),zlib:require('zlib')};
const m={};
for(const [name,api] of Object.entries(modules)){
 const exports={};
 for(const k of Object.getOwnPropertyNames(api).filter(k=>!k.startsWith('_')).sort()){
   try{exports[k]=typeof api[k]}catch{exports[k]='unavailable'}
 }
 m[name]=exports;
}
const result={status:'PASS',modules:m};
if(typeof cavettoEmit==='function'){
 cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify(result)],['insert',1,2,null]]));
}else console.log('result='+JSON.stringify(result));
