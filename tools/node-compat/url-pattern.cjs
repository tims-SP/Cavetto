// Spec: docs/specs/node-compat.md. Use the URLPattern polyfill for matching;
// convert public dictionaries and overloads before entering the parser.
const {URLPattern: Matcher}=require('urlpattern-polyfill');
const keys=['hash','hostname','password','pathname','port','protocol','search','username'];
const patterns=new WeakMap();
const coded=(code,message)=>Object.assign(TypeError(message),{code});
function input(value){
 if(typeof value==='string')return value;
 if(value==null)return {};
 if(typeof value!=='object'&&typeof value!=='function')throw coded('ERR_INVALID_ARG_TYPE','input must be a string or an object');
 const out={};
 for(const key of ['baseURL',...keys]){
  const part=value[key];
  if(part!==undefined)out[key]=String(part);
 }
 return out;
}
function matcher(owner){
 const instance=patterns.get(owner);
 if(!instance)throw TypeError('Illegal invocation');
 return instance;
}
function URLPattern(source,base,options){
 if(!new.target)throw coded('ERR_CONSTRUCT_CALL_REQUIRED','Class constructor URLPattern cannot be invoked without new');
 const init=input(source);
 if(arguments.length===3||typeof base==='string'){
  if(base==null)base=String(base);
  if(typeof base!=='string')throw coded('ERR_INVALID_ARG_TYPE','second argument must be a string');
 }else{
  options=base;
  base=undefined;
 }
 if(options!=null&&typeof options!=='object')throw coded('ERR_INVALID_ARG_TYPE','options must be an object');
 const flags={ignoreCase:Boolean(options?.ignoreCase)};
 try{
  patterns.set(this,base===undefined?new Matcher(init,flags):new Matcher(init,base,flags));
 }catch{throw coded('ERR_INVALID_URL_PATTERN','Failed to construct URLPattern')}
}
function match(self,method,value,base){
 const pattern=matcher(self);
 const init=input(value);
 if(base!==undefined){
  if(base===null)base='null';
  if(typeof base!=='string')throw coded('ERR_INVALID_ARG_TYPE','baseURL must be a string');
  if(typeof init!=='string')throw coded('ERR_OPERATION_FAILED','Failed to '+method+' URLPattern');
 }
 return pattern[method](init,base);
}
Object.defineProperty(URLPattern.prototype,Symbol.toStringTag,{value:'URLPattern',configurable:true});
for(const key of [...keys,'hasRegExpGroups']){
 Object.defineProperty(URLPattern.prototype,key,{enumerable:true,configurable:true,get(){return matcher(this)[key]}});
}
URLPattern.prototype.test=function test(value,base){return match(this,'test',value,base)};
URLPattern.prototype.exec=function exec(value,base){
 const result=match(this,'exec',value,base);
 if(!result)return null;
 const out={};
 for(const key of [...keys,'inputs'].sort()){
  const item=result[key];
  out[key]=key==='inputs'?item:{groups:item.groups,input:item.input};
 }
 return out;
};
module.exports=URLPattern;
