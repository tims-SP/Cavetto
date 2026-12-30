// Spec: docs/specs/node-compat.md
// Keep the existing native convenience jobs and the portable DEFLATE fallback.
const portable=require('./zlib.cjs'),{taskSync,taskAsync}=require('./bridge.cjs'),{Buffer}=require('buffer');
const {codecBytes,validateCodecCallback,outputError}=require('./codec-options.ts');
const {installCodecConstants,installCodecs,installZstd,opts,buffer}=require('./zlib-codecs.cjs');
const {finishRequest}=require('./request-completion.ts');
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
  finishRequest(taskAsync('zlib.'+k,args,codecBytes(d)),v=>cb(null,buffer(v)),e=>cb(outputError(e,args[1])));
 };
}

installCodecConstants(out);

function payload(data,dict){
  const raw=codecBytes(data,dict?.length);
  if(!dict?.length)return raw;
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
