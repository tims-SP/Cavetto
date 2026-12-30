// Spec: docs/specs/node-compat.md
function validateRmdirOptions(o={}){
 const {invalidType}=require('./module-errors.ts');
 if(!o||typeof o!=='object'||Array.isArray(o))throw invalidType('options','object',o);
 const opts={retryDelay:100,maxRetries:0,recursive:false,force:false,...o};
 if(typeof opts.recursive!=='boolean')throw invalidType('options.recursive','boolean',opts.recursive);
 for(const key of ['retryDelay','maxRetries']){
   const value=opts[key];
   if(typeof value!=='number')throw invalidType('options.'+key,'number',value);
   require('./fs-metadata.ts').numberInRange(value,'options.'+key,key==='retryDelay'?0x7fffffff:0xffffffff);
 }
 return opts;
}
function validateRmOptions(options){
 const opts=validateRmdirOptions(options);
 if(typeof opts.force!=='boolean')
   throw require('./module-errors.ts').invalidType('options.force','boolean',opts.force);
 return opts;
}
module.exports={validateRmdirOptions,validateRmOptions};
