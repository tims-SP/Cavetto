// Spec: docs/specs/node-compat.md
// Keep the existing native convenience jobs and the portable DEFLATE fallback.
const portable=require('./zlib.cjs'),{taskSync,taskAsync}=require('./bridge.cjs'),{Buffer}=require('buffer');
const {codecBytes,validateCodecCallback,outputError}=require('./codec-options.ts');
const {installCodecs,installZstd,opts,buffer,coded,limit}=require('./zlib-codecs.cjs');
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
installZstd(out,NativeCodecStream,fast);
module.exports=out;
