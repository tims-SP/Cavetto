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
// A recursive retry gets a new permission check and compares the original
// directory entry's exact identity before removing anything. Keep the whole
// backoff bounded, including when retryDelay is zero.
const transient=new Set(['EBUSY','EMFILE','ENFILE','ENOTEMPTY','EPERM']);
function removal(op,path,options){
 const {recursive,retryDelay,maxRetries}=options;
 const force=op==='rm'&&options.force;
 const args=[op,path,recursive,force];
 const retry=process.platform==='linux'&&recursive&&maxRetries>0;
 let attempts=0,remaining=30000;
 function delay(error){
   if(!transient.has(error.code)||attempts>=maxRetries)throw error;
   const ms=Math.max(1,++attempts*retryDelay);
   if(ms>remaining)throw error;
   remaining-=ms;
   return ms;
 }
 return {args,force,retry,delay};
}
function removeSync(invoke,op,path,options){
 const {args,force,retry,delay}=removal(op,path,options);
 if(!retry){invoke(...args);return}
 let stat;
 try{stat=invoke('lstat',path,true)}
 catch(error){if(force&&error.code==='ENOENT')return;throw error}
 args.push([stat.dev,stat.ino]);
 for(;;){
   try{invoke(...args);return}
   catch(error){
     if(error.code==='ENOENT')return;
     const ms=delay(error);
     // The VM clock rejects a wait that would outlive this execution turn
     // and wakes immediately on interruption. Never block a host worker.
     if(require('./bridge.cjs').rpc('wasi_clock_wait',ms*1e6)!==true)throw error;
   }
 }
}
async function removeAsync(invoke,op,path,options){
 const {args,force,retry,delay}=removal(op,path,options);
 if(!retry){await invoke(...args);return}
 let stat;
 try{stat=await invoke('lstat',path,true)}
 catch(error){if(force&&error.code==='ENOENT')return;throw error}
 args.push([stat.dev,stat.ino]);
 for(;;){
   try{await invoke(...args);return}
   catch(error){
     if(error.code==='ENOENT')return;
     await require('./timer-promises.cjs').setTimeout(delay(error));
   }
 }
}
module.exports={validateRmdirOptions,validateRmOptions,removeSync,removeAsync};
