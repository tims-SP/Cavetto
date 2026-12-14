// Pure URL form codec. Null prototype prevents special-key prototype mutation.
const unescape=value=>{try{return decodeURIComponent(value)}catch{return new URLSearchParams('x='+value.replace(/&/g,'%26').replace(/\+/g,'%2B')).get('x')}};
const escape=value=>encodeURIComponent(String(value));
function parse(input,sep='&',eq='=',options={}){
 const out=Object.create(null);if(typeof input!=='string'||!input)return out;
 sep=sep||'&';eq=eq||'=';const decode=options.decodeURIComponent||unescape,limit=typeof options.maxKeys==='number'?options.maxKeys:1000;
 let start=0,n=0;while(start<=input.length&&(limit<=0||n++<limit)){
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
module.exports={escape,unescape,parse,decode:parse,stringify,encode:stringify};
