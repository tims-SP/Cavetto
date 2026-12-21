// Spec: docs/specs/node-compat.md
function validateRmdirOptions(o={}){
 const {invalidType}=require('./module-errors.ts');
 if(!o||typeof o!=='object'||Array.isArray(o))throw invalidType('options','object',o);
 const opts={retryDelay:100,maxRetries:0,recursive:false,...o};
 if(typeof opts.recursive!=='boolean')throw invalidType('options.recursive','boolean',opts.recursive);
 for(const key of ['retryDelay','maxRetries']){
   const value=opts[key];
   if(typeof value!=='number')throw invalidType('options.'+key,'number',value);
   if(!Number.isInteger(value)||value<0)throw Object.assign(
    RangeError('The value of "options.'+key+'" is out of range. It must be a non-negative integer. Received '+value),{code:'ERR_OUT_OF_RANGE'});
 }
 return opts;
}
module.exports={validateRmdirOptions};
