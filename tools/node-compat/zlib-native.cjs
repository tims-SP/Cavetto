// Native acceleration is a provider change, not a second Node API. Web keeps
// the same portable codec. DEFLATE streams still use browserify-zlib.
const portable=require('./zlib.cjs'),{taskSync,taskAsync}=require('./bridge.cjs'),{Buffer}=require('buffer');
const {numeric,dictionary,codecBytes,codecOutputLimit,validateCodecCallback,outputError}=require('./codec-options.ts');
const out={...portable};
function opts(o,highest=9){
 const level=o?.level??-1;
 if(typeof level!=='number')throw Object.assign(TypeError('invalid compression options'),{code:'ERR_INVALID_ARG_TYPE'});
 if(!Number.isInteger(level)||level<-1||level>highest)throw Object.assign(RangeError('compression options out of range'),{code:'ERR_OUT_OF_RANGE'});
 return [level,codecOutputLimit(o?.maxOutputLength)];
}
function supported(o){return o===undefined||o===null||(typeof o==='object'&&Object.keys(o).every(k=>k==='level'||k==='maxOutputLength'))}
const buffer=v=>Buffer.from(v.buffer,v.byteOffset,v.byteLength);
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

// Keep Node callbacks and Transform finalization on the same native job path.
const {Transform,finished,addAbortSignal}=require('stream');
const abi=require('./linux-constants.json');
out.constants=Object.freeze({...abi.zlib,Z_MAX_CHUNK:Infinity});
for(const name of abi.zlibExports)Object.defineProperty(out,name,{value:out.constants[name]});
const coded=(error,code)=>Object.assign(error,{code});
const limit=8*1024*1024;
function codecOptions(method, options={}) {
  const zstd=method.startsWith('zstd'), encode=method.endsWith('Compress');
  const params=options.params??{};
  const param=encode?(zstd?100:1):undefined;
  const pledge=options.pledgedSrcSize;
  if(zstd){
    if(pledge!==undefined)streamInteger('pledgedSrcSize',pledge,0,Number.MAX_SAFE_INTEGER);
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
  if(Object.keys(options).some(k=>k!=='maxOutputLength'&&k!=='params'&&k!=='dictionary'&&k!=='rejectGarbageAfterEnd'&&(!zstd||k!=='pledgedSrcSize'))||
      Object.keys(params).some(k=>param===undefined||k!==String(param))){
    throw coded(Error('unsupported codec option'),'ENOTSUP');
  }
  const dict=dictionary(options.dictionary);
  if(dict?.length>limit)throw coded(RangeError('dictionary budget'),'EFBIG');
  const [level,max]=opts({level:encode?params[param]:-1,maxOutputLength:options.maxOutputLength},zstd?22:11);
  return {args:[level,max,dict?.length??0,pledge,options.rejectGarbageAfterEnd===true],dict:dict&&Buffer.from(dict)};
}
function payload(data,dict){
  const raw=codecBytes(data);
  if(!dict?.length)return raw;
  if(dict.length+raw.length>limit)throw coded(RangeError('codec input budget'),'EFBIG');
  return Buffer.concat([dict,raw]);
}
function codecError(error,max){
  if(error?.code==='Z_BUF_ERROR')return Object.assign(Error('unexpected end of file'),{
    code:error.code,errno:out.constants.Z_BUF_ERROR
  });
  if(error?.code==='ERR_TRAILING_JUNK_AFTER_STREAM_END'){
    return coded(Error('Trailing junk found after the end of the compressed stream'),error.code);
  }
  if(error?.code==='ERR_ZSTD_SRC_SIZE')return Object.assign(Error('Src size is incorrect'),{
    code:'ZSTD_error_srcSize_wrong',errno:out.constants.ZSTD_error_srcSize_wrong
  });
  if(error?.code==='Z_DATA_ERROR')return coded(Error('Decompression failed'),'ERR_DECOMPRESSION_FAILED');
  return outputError(error,max);
}
function submit(op,config,data,callback){
  const {args,dict}=config;
  taskAsync(op,args,payload(data,dict)).then(v=>callback(null,buffer(v)),e=>callback(codecError(e,args[1])));
}
// A zero-length write participates in the same queue as ordinary data. This
// preserves the order of writes, explicit flushes, corking and end().
const flushMarkers=new WeakMap();
function streamInteger(name,value,min,max,option=true){
  numeric(name,value,min,max,option);
  if(!Number.isInteger(value))throw coded(RangeError(name+' must be an integer'),'ERR_OUT_OF_RANGE');
  return value;
}
function closeSlot(id){
  try{taskSync('zlib.stream.close',[id])}catch{} // The authority may have already shut down.
}
const collected=typeof FinalizationRegistry==='function'?new FinalizationRegistry(closeSlot):null;

for (const method of ['brotliCompress', 'brotliDecompress', 'zstdCompress', 'zstdDecompress']) {
  const op='zlib.'+method;
  out[method+'Sync']=(data,options)=>{
    const {args,dict}=codecOptions(method,options??{});
    try{return buffer(taskSync(op,args,payload(data,dict)))}catch(e){throw codecError(e,args[1])}
  };
  out[method]=(data,options,callback)=>{
    if(typeof options==='function'){callback=options;options=undefined}
    validateCodecCallback(callback);
    submit(op,codecOptions(method,options??{}),data,callback);
  };
  class Codec extends Transform{
    #config; #id; #pending; #resume; #ended=false;
    #flushFlag; #finishFlag; #chunkSize; #remaining;
    constructor(options){
      const {flush=0,finishFlush=2,chunkSize=16384,highWaterMark,readableHighWaterMark,
        writableHighWaterMark,signal,...codec}=options??{};
      super({highWaterMark,readableHighWaterMark,writableHighWaterMark});
      this.#flushFlag=streamInteger('flush',flush,0,2);
      this.#finishFlag=streamInteger('finishFlush',finishFlush,0,2);
      this.#chunkSize=streamInteger('chunkSize',chunkSize,64,Infinity);
      this.#config=codecOptions(method,codec);
      this.#remaining=limit-this.#config.args[2];
      this.bytesWritten=0;
      if(signal!==undefined)addAbortSignal(signal,this);
    }
    flush(kind,callback){
      if(typeof kind==='function'){callback=kind;kind=undefined}
      if(callback!==undefined)validateCodecCallback(callback);
      const flag=kind===undefined?1:streamInteger('kind',kind,0,2,false);
      if(this.writableFinished){if(callback)process.nextTick(callback);return}
      if(this.writableEnded){if(callback)this.once('end',callback);return}
      const marker=Buffer.alloc(0);
      flushMarkers.set(marker,flag);
      this.write(marker,callback);
    }
    close(callback){
      if(callback!==undefined){validateCodecCallback(callback);finished(this,callback)}
      this.destroy();
    }
    _transform(chunk,encoding,callback){
      this.#write(chunk,flushMarkers.get(chunk)??this.#flushFlag,false,callback);
    }
    _flush(callback){
      if(this.#ended)return callback();
      this.#write(Buffer.alloc(0),this.#finishFlag,true,callback);
    }
    #write(chunk,flag,final,callback){
      if(this.#ended)return callback(coded(Error('write after finish'),'ERR_STREAM_WRITE_AFTER_END'));
      const length=chunk.byteLength;
      if(length>this.#remaining)return callback(coded(RangeError('codec input budget'),'EFBIG'));
      const {args,dict}=this.#config;
      if(this.#id===undefined){
        try{
          this.#id=taskSync('zlib.stream.open',[method,args[0],args[1],args[3],args[4]],dict);
          collected?.register(this,this.#id,this);
          this.#config.dict=undefined;
        }catch(error){this.#release();return callback(codecError(error,args[1]))}
      }
      this.#pending=callback;
      taskAsync('zlib.stream.write',[this.#id,flag],chunk).then(value=>{
        if(this.#pending!==callback)return;
        this.#remaining-=length;
        this.bytesWritten+=length;
        if(final||flag===2){
          this.#ended=true;
          this.#release(flag===2);
        }
        this.#publish(buffer(value),0);
      },error=>{
        if(this.#pending!==callback)return;
        this.#pending=undefined;
        this.#release();
        callback(codecError(error,args[1]));
      });
    }
    #publish(data,offset){
      while(data.length-offset>this.#chunkSize){
        const end=offset+this.#chunkSize;
        const ready=this.push(data.subarray(offset,end));
        if(!this.#pending)return; // A data listener may have closed the stream.
        offset=end;
        if(!ready){
          this.#resume=()=>this.#publish(data,offset);
          return;
        }
      }
      const done=this.#pending;
      this.#pending=undefined;
      done(null,data.length>offset?data.subarray(offset):undefined);
    }
    _read(size){
      const resume=this.#resume;
      if(!resume)return super._read(size);
      this.#resume=undefined;
      resume();
    }
    #release(finished=false){
      if(this.#id===undefined)return;
      collected?.unregister(this);
      if(!finished)closeSlot(this.#id);
      this.#id=undefined;
    }
    _destroy(error,callback){
      this.#release();
      this.#resume=undefined;
      const pending=this.#pending;
      this.#pending=undefined;
      if(pending)pending(error??coded(Error('codec stream destroyed'),'ERR_STREAM_DESTROYED'));
      callback(error);
    }
  }
  const name=method[0].toUpperCase()+method.slice(1);
  Object.defineProperty(Codec,'name',{value:name});
  out[name]=method.startsWith('brotli')
    ?new Proxy(Codec,{apply:(ctor,_,args)=>Reflect.construct(ctor,args)}):Codec;
  out['create'+name]=options=>new Codec(options);
}
module.exports=out;
