// Spec: docs/specs/node-compat.md
// Keep the existing native convenience jobs and the portable DEFLATE fallback.
const portable=require('./zlib.cjs'),{taskSync,taskAsync}=require('./bridge.cjs'),{Buffer}=require('buffer');
const {codecBytes,validateCodecCallback,outputError}=require('./codec-options.ts');
const {installCodecs,opts,buffer,coded,limit,codecParameters}=require('./zlib-codecs.cjs');
const out={...portable};
function supported(o){return o===undefined||o===null||(typeof o==='object'&&Object.keys(o).every(k=>k==='level'||k==='maxOutputLength'))}
for(const k of ['gzip','gunzip','deflate','inflate','deflateRaw','inflateRaw','unzip']){
 out[k+'Sync']=(d,o)=>{
  if(!supported(o))return portable[k+'Sync'](d,o);
  const args=opts(o),data=codecBytes(d);
  try{return buffer(taskSync('zlib.'+k,args,data))}catch(e){throw outputError(e,args[1])}
 };
 out[k]=(d,o,cb)=>{
  if(typeof o==='function'){cb=o;o={}}
  if(!supported(o))return portable[k](d,o,cb);
  const args=opts(o);
  validateCodecCallback(cb);
  taskAsync('zlib.'+k,args,codecBytes(d)).then(v=>cb(null,buffer(v)),e=>cb(outputError(e,args[1])));
 };
}

const abi=require('./linux-constants.json');
out.constants=Object.freeze({...abi.zlib,Z_MAX_CHUNK:Infinity});
for(const name of abi.zlibExports)Object.defineProperty(out,name,{value:out.constants[name]});

function zstdSettings(params,encode){
  const settings=Object.create(null);
  let level;
  for(const [n,v] of codecParameters(params,encode?2000:1000,'zstd','ERR_ZSTD_INVALID_PARAM')){
    if(encode&&n===100){level=v;continue}
    const window=n===(encode?101:100);
    let valid;
    if(window)valid=v===0||v>=10&&v<=31;
    else if(encode&&n===105)valid=v===0||v>=3&&v<=7;
    else if(encode&&n===106)valid=v>=0&&v<=131072;
    else if(encode&&n===107)valid=v>=0&&v<=9;
    else if(encode&&n>=200&&n<=202)valid=v===0||v===1;
    else throw coded(Error('unsupported zstd parameter'),'ENOTSUP');
    if(!valid||!Number.isInteger(v))throw coded(Error('Setting parameter failed'),'ERR_ZLIB_INITIALIZATION_FAILED');
    if(window&&v>23)throw coded(Error('zstd window exceeds codec budget'),'ENOTSUP');
    settings[n]=v;
  }
  return {level,settings};
}
function payload(data,dict){
  const raw=codecBytes(data);
  if(!dict?.length)return raw;
  if(dict.length+raw.length>limit)throw coded(RangeError('codec input budget'),'EFBIG');
  return Buffer.concat([dict,raw]);
}
const {NativeCodecStream}=require('./native-codec-stream.ts');
const fast={
  run:(op,args,dict,data)=>taskAsync(op,args,payload(data,dict)),
  runSync:(op,args,dict,data)=>taskSync(op,args,payload(data,dict)),
};
installCodecs(out,NativeCodecStream,fast);
installCodecs(out,NativeCodecStream,fast,{
  name:'zstd',settings:zstdSettings,highest:22,maxFlush:2,pledge:true,
  error(error){
    if(error?.code==='ERR_ZSTD_SRC_SIZE')return Object.assign(Error('Src size is incorrect'),{
      code:'ZSTD_error_srcSize_wrong',errno:out.constants.ZSTD_error_srcSize_wrong
    });
  },
});
module.exports=out;
