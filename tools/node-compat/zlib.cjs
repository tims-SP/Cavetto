// One existing portable streaming codec for native and WASI/Web.
const zlib=require('browserify-zlib');
const crc=require('pako/lib/zlib/crc32');
const {Buffer}=require('buffer');
const {deflateOptions,numeric,codecBytes,codecOutputLimit,validateCodecCallback,outputError}=require('./codec-options.ts');
function crc32(data,value=0){
 if(typeof data==='string')data=Buffer.from(data);
 if(!ArrayBuffer.isView(data))throw Object.assign(TypeError('invalid CRC32 data'),{code:'ERR_INVALID_ARG_TYPE'});
 if(typeof value!=='number')throw Object.assign(TypeError('invalid CRC32 value'),{code:'ERR_INVALID_ARG_TYPE'});
 if(!Number.isInteger(value)||value<0||value>0xffffffff)throw Object.assign(RangeError('CRC32 out of range'),{code:'ERR_OUT_OF_RANGE'});
 const a=Buffer.from(data.buffer,data.byteOffset,data.byteLength);
 return crc(value,a,a.length,0)>>>0;
}
const exportsWithBudgets={...zlib,crc32};
function oneShot(method,o){
 if(o===undefined||o===null)o={};
 if(typeof o!=='object')throw Object.assign(TypeError('compression options'),{code:'ERR_INVALID_ARG_TYPE'});
 const {maxOutputLength,...options}=o;
 options.maxOutputLength=codecOutputLimit(maxOutputLength);
 return method==='deflate'||method==='deflateRaw'?deflateOptions(options):options;
}
for(const k of ['gzip','gunzip','deflate','inflate','deflateRaw','inflateRaw','unzip']){
 exportsWithBudgets[k+'Sync']=(d,o)=>{
  const options=oneShot(k,o),data=codecBytes(d);
  try{return zlib[k+'Sync'](data,options)}catch(e){throw outputError(e,options.maxOutputLength)}
 };
 exportsWithBudgets[k]=(d,o,cb)=>{
  if(typeof o==='function'){cb=o;o={}}
  const options=oneShot(k,o);
  validateCodecCallback(cb);
  return zlib[k](codecBytes(d),options,(error,value)=>{
   if(error)return cb(outputError(error,options.maxOutputLength));
   cb(null,value);
  });
 };
}
module.exports=exportsWithBudgets;

const constants=Object.fromEntries(Object.entries(zlib).filter(([name])=>name.startsWith('Z_')));
if(typeof __CAVETTO_WEB__!=='undefined'&&__CAVETTO_WEB__){
 const {hasWebCodecs,WebCodecStream}=require('./web-codec-stream.ts');
 if(hasWebCodecs){
  // Node exposes codec parameters only on zlib.constants. Keep the portable
  // surface unchanged when the application has no WASI codec binding.
  for(const [name,value] of Object.entries(require('./linux-constants.json').zlib)){
   if(name.startsWith('BROTLI_')||name.startsWith('ZSTD_'))constants[name]=value;
  }
  const {installCodecs,installZstd}=require('./zlib-codecs.cjs');
  installCodecs(exportsWithBudgets,WebCodecStream);
  installZstd(exportsWithBudgets,WebCodecStream);
 }
}
exportsWithBudgets.constants=Object.freeze(constants);
for(const name of ['Deflate','DeflateRaw']){
 const Base=zlib[name];
 class Compressor extends Base{
  constructor(options){super(deflateOptions(options??{}))}
  params(level,strategy,cb){
   numeric('level',level,-1,9,false);
   numeric('strategy',strategy,0,4,false);
   return super.params(level,strategy,cb);
  }
 }
 Object.defineProperty(Compressor,'name',{value:name});
 exportsWithBudgets[name]=new Proxy(Compressor,{apply:(ctor,_,args)=>Reflect.construct(ctor,args)});
 exportsWithBudgets['create'+name]=options=>new Compressor(options);
}
