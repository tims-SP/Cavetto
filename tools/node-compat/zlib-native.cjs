// Native acceleration is a provider change, not a second Node API. Web keeps
// the same portable codec. Stateful streams still use browserify-zlib.
const portable=require('./zlib.cjs'),{taskSync,taskAsync}=require('./bridge.cjs'),{Buffer}=require('buffer');
const out={...portable};
const input=data=>typeof data==='string'?Buffer.from(data):ArrayBuffer.isView(data)?Buffer.from(data.buffer,data.byteOffset,data.byteLength):data instanceof ArrayBuffer?Buffer.from(data):(()=>{throw Object.assign(TypeError('invalid compression input'),{code:'ERR_INVALID_ARG_TYPE'})})();
function opts(o,highest=9){
 const level=o?.level??-1,max=o?.maxOutputLength??8*1024*1024;
 if(typeof level!=='number'||typeof max!=='number')throw Object.assign(TypeError('invalid compression options'),{code:'ERR_INVALID_ARG_TYPE'});
 if(!Number.isInteger(level)||level<-1||level>highest||!Number.isSafeInteger(max)||max<1)throw Object.assign(RangeError('compression options out of range'),{code:'ERR_OUT_OF_RANGE'});
 return [level,Math.min(max,8*1024*1024)];
}
function supported(o){return o===undefined||o===null||(typeof o==='object'&&Object.keys(o).every(k=>k==='level'||k==='maxOutputLength'))}
const buffer=v=>Buffer.from(v.buffer,v.byteOffset,v.byteLength);
function bytes(d){const v=input(d);if(v.length>8*1024*1024)throw Object.assign(RangeError('codec input budget'),{code:'EFBIG'});return v}
for(const k of ['gzip','gunzip','deflate','inflate','deflateRaw','inflateRaw','unzip']){
 out[k+'Sync']=(d,o)=>{if(!supported(o))return portable[k+'Sync'](d,o);return buffer(taskSync('zlib.'+k,opts(o),bytes(d)))};
 out[k]=(d,o,cb)=>{if(typeof o==='function'){cb=o;o={}}if(typeof cb!=='function')throw TypeError('callback required');if(!supported(o))return portable[k](d,o,cb);taskAsync('zlib.'+k,opts(o),bytes(d)).then(v=>cb(null,buffer(v)),cb)};
}

// Keep Node callbacks and Transform finalization on the same native job path.
const {Transform}=require('stream');
const {numeric,dictionary}=require('./codec-options.ts');
const abi=require('./linux-constants.json');
out.constants=Object.freeze({...abi.zlib,Z_MAX_CHUNK:Infinity});
for(const name of abi.zlibExports)Object.defineProperty(out,name,{value:out.constants[name]});
const coded=(error,code)=>Object.assign(error,{code});
const limit=8*1024*1024;
function codecOptions(method, options={}) {
  const zstd=method.startsWith('zstd'), encode=method.endsWith('Compress');
  const params=options.params??{};
  const param=encode?(zstd?100:1):undefined;
  if(zstd){
    for(const name of ['flush','finishFlush']){
      if(options[name]!==undefined)numeric(name,options[name],0,2);
    }
    for(const key of Object.keys(params)){
      const n=Number(key);
      if(String(n)!==key||!Number.isInteger(n)||n<0||n>(encode?2000:1000))
        throw coded(RangeError(key+' is not a valid zstd parameter'),'ERR_ZSTD_INVALID_PARAM');
      const v=params[key];
      if((encode&&n===107&&(v<0||v>9))||(!encode&&n===100&&v!==0&&(v<10||v>31)))
        throw coded(Error('Setting parameter failed'),'ERR_ZLIB_INITIALIZATION_FAILED');
    }
  }
  if(Object.keys(options).some(k=>k!=='maxOutputLength'&&k!=='params'&&(zstd||k!=='dictionary'))||
      Object.keys(params).some(k=>param===undefined||k!==String(param))){
    throw coded(Error('unsupported codec option'),'ENOTSUP');
  }
  const dict=dictionary(options.dictionary);
  if(dict?.length>limit)throw coded(RangeError('dictionary budget'),'EFBIG');
  const [level,max]=opts({level:encode?params[param]:-1,maxOutputLength:options.maxOutputLength},zstd?22:11);
  return {args:[level,max,dict?.length??0],dict:dict&&Buffer.from(dict)};
}
function payload(data,dict){
  const raw=bytes(data);
  if(!dict?.length)return raw;
  if(dict.length+raw.length>limit)throw coded(RangeError('codec input budget'),'EFBIG');
  return Buffer.concat([dict,raw]);
}
function codecError(error,max){
  if(error.code==='ERR_BUFFER_TOO_LARGE')
    return coded(RangeError('Cannot create a Buffer larger than '+max+' bytes'),error.code);
  if(error.code==='Z_DATA_ERROR')return coded(Error('Decompression failed'),'ERR_DECOMPRESSION_FAILED');
  return error;
}
function submit(op,config,data,callback){
  const {args,dict}=config;
  taskAsync(op,args,payload(data,dict)).then(v=>callback(null,buffer(v)),e=>callback(codecError(e,args[1])));
}
for (const method of ['brotliCompress', 'brotliDecompress', 'zstdCompress', 'zstdDecompress']) {
  const op='zlib.'+method;
  out[method+'Sync']=(data,options)=>{
    const {args,dict}=codecOptions(method,options??{});
    try{return buffer(taskSync(op,args,payload(data,dict)))}catch(e){throw codecError(e,args[1])}
  };
  out[method]=(data,options,callback)=>{
    if(typeof options==='function'){callback=options;options=undefined}
    if(typeof callback!=='function')throw coded(TypeError('callback required'),'ERR_INVALID_ARG_TYPE');
    submit(op,codecOptions(method,options??{}),data,callback);
  };
  // Bounded transforms buffer through end(). They do not support mid-stream flush.
  class Codec extends Transform{
    #config; #chunks=[]; #length=0;
    constructor(options){super();this.#config=codecOptions(method,options??{})}
    _transform(chunk,encoding,cb){
      this.#length+=chunk.length;
      if(this.#length+this.#config.args[2]>limit)return cb(coded(RangeError('codec input budget'),'EFBIG'));
      if(chunk.length)this.#chunks.push(Buffer.from(chunk));
      cb();
    }
    _flush(cb){
      const data=Buffer.concat(this.#chunks,this.#length);
      this.#chunks=[];
      try{submit(op,this.#config,data,cb)}catch(e){cb(e)}
    }
  }
  const name=method[0].toUpperCase()+method.slice(1);
  Object.defineProperty(Codec,'name',{value:name});
  out[name]=Codec;
  out['create'+name]=options=>new Codec(options);
}
module.exports=out;
