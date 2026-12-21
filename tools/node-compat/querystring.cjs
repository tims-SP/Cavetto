// Pure URL form codec. Null prototype prevents special-key prototype mutation.
const {Buffer}=require('buffer');
const nibble=code=>code>=48&&code<=57?code-48:code>=65&&code<=70?code-55:code>=97&&code<=102?code-87:-1;
function unescapeBuffer(value,spaces=false){
 const result=Buffer.alloc(value.length);
 let n=0;
 for(let i=0;i<value.length;i++){
  let code=value.charCodeAt(i);
  if(code===43&&spaces)code=32;
  else if(code===37&&i+2<value.length){
   const hi=nibble(value.charCodeAt(i+1)),lo=nibble(value.charCodeAt(i+2));
   if(hi>=0&&lo>=0){code=hi*16+lo;i+=2}
  }
  result[n++]=code;
 }
 return result.subarray(0,n);
}
function unescape(value,spaces){try{return decodeURIComponent(value)}catch{return unescapeBuffer(value,spaces).toString()}}
function escape(value){
 const input=typeof value==='object'&&value!==null?String(value):''+value;
 // Node combines a surrogate and the following UTF-16 code unit even for
 // malformed pairs. A trailing surrogate is an ERR_INVALID_URI.
 const text=input.replace(/[\ud800-\udfff][\s\S]?/g,pair=>{
  if(pair.length<2)throw Object.assign(new URIError('URI malformed'),{code:'ERR_INVALID_URI'});
  return String.fromCodePoint(0x10000+((pair.charCodeAt(0)&1023)<<10)+(pair.charCodeAt(1)&1023));
 });
 return encodeURIComponent(text);
}
function parse(input,sep='&',eq='=',options={}){
 const out=Object.create(null);if(typeof input!=='string'||!input)return out;
 sep=sep||'&';eq=eq||'=';const decode=options.decodeURIComponent||unescape,limit=typeof options.maxKeys==='number'?options.maxKeys:1000;
 let start=0,n=0;while(start<=input.length&&(!(limit>0)||n++<limit)){
  let end=input.indexOf(sep,start);if(end<0)end=input.length;
  const part=input.slice(start,end);start=end+sep.length;if(!part)continue;
  const at=part.indexOf(eq),k=decode((at<0?part:part.slice(0,at)).replace(/\+/g,' ')),v=decode((at<0?'':part.slice(at+eq.length)).replace(/\+/g,' '));
  if(Object.hasOwn(out,k))out[k]=[].concat(out[k],v);else out[k]=v;
 }return out
}
function stringify(o,sep='&',eq='=',options={}){
 if(!o||typeof o!=='object')return '';const encode=options.encodeURIComponent||escape;
 const scalar=v=>typeof v==='string'||typeof v==='boolean'||typeof v==='bigint'||typeof v==='number'&&Number.isFinite(v)?String(v):'';
 const result=[];for(const k of Object.keys(o))for(const v of [].concat(o[k]))result.push(encode(k)+eq+encode(scalar(v)));return result.join(sep||'&')
}
module.exports={escape,unescape,unescapeBuffer,parse,decode:parse,stringify,encode:stringify};
