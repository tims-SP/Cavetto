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
const codecKeys=new Set(['info','maxOutputLength','params','dictionary','rejectGarbageAfterEnd','flush','finishFlush','chunkSize']);
const maxFlush=method=>method.startsWith('brotli')?3:2;
function* codecParameters(params,maximum,codec,code){
  for(const key of Object.keys(params)){
    const n=Number(key);
    if(String(n)!==key||!Number.isInteger(n)||n<0||n>maximum)
      throw coded(RangeError(key+' is not a valid '+codec+' parameter'),code);
    const raw=params[key];
    if(typeof raw!=='number'&&typeof raw!=='boolean')
      throw coded(TypeError('options.params[key] must be a number'),'ERR_INVALID_ARG_TYPE');
    yield [n,Number(raw)];
  }
}
function brotliSettings(params,encode){
  const settings=Object.create(null);
  let level;
  for(const [n,v] of codecParameters(params,8,'Brotli','ERR_BROTLI_INVALID_PARAM')){
    if(encode&&n===1){level=v;continue}
    if(!encode){
      if(n<=1&&v===0)continue;
      throw coded(Error('unsupported Brotli decoder parameter'),'ENOTSUP');
    }
    let valid;
    if(n===0)valid=v>=0&&v<=2;
    else if(n===2)valid=v>=10&&v<=24;
    else if(n===3)valid=v===0||v>=16&&v<=24;
    else if(n===4)valid=v===0||v===1;
    else if(n===5)valid=v>=0&&v<=0xffffffff;
    else if(n===6&&v===0)continue;
    else throw coded(Error('unsupported Brotli parameter'),'ENOTSUP');
    if(!valid||!Number.isInteger(v))throw coded(Error('Setting parameter failed'),'ERR_ZLIB_INITIALIZATION_FAILED');
    if(((n===2||n===3)&&v>20)||(n===5&&v>limit))
      throw coded(Error('Brotli parameter exceeds codec budget'),'ENOTSUP');
    settings[n]=v;
  }
  return {level,settings};
}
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
function codecOptions(method, options={}) {
  const zstd=method.startsWith('zstd'), encode=method.endsWith('Compress');
  const params=options.params??{};
  const {flush=0,finishFlush=2,chunkSize=16384,pledgedSrcSize:pledge}=options;
  streamInteger('flush',flush,0,maxFlush(method));
  streamInteger('finishFlush',finishFlush,0,maxFlush(method));
  streamInteger('chunkSize',chunkSize,64,Infinity);
  if(zstd&&pledge!==undefined)streamInteger('pledgedSrcSize',pledge,0,Number.MAX_SAFE_INTEGER);
  const tuning=zstd?zstdSettings(params,encode):brotliSettings(params,encode);
  if(Object.keys(options).some(k=>!codecKeys.has(k)&&(!zstd||k!=='pledgedSrcSize'))){
    throw coded(Error('unsupported codec option'),'ENOTSUP');
  }
  const dict=dictionary(options.dictionary);
  if(dict?.length>limit)throw coded(RangeError('dictionary budget'),'EFBIG');
  const [level,max]=opts({level:tuning.level,maxOutputLength:options.maxOutputLength},zstd?22:11);
  return {args:[level,max,dict?.length??0,pledge,options.rejectGarbageAfterEnd===true,finishFlush,tuning.settings],
    dict:dict&&Buffer.from(dict),flush,chunkSize};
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
  const {args,dict,flush}=config;
  taskAsync(op,[...args,flush],payload(data,dict)).then(v=>callback(null,buffer(v)),e=>callback(codecError(e,args[1])));
}
// Return the Transform that actually processed the input. Compression and
// finalization stay on its asynchronous native write path.
function submitInfo(engine,input,callback){
  const chunks=[];
  let total=0;
  function collect(chunk){chunks.push(chunk);total+=chunk.length}
  function fail(error){
    engine.off('data',collect);
    engine.off('end',done);
    callback(error);
  }
  function done(){
    engine.off('data',collect);
    engine.off('error',fail);
    const bytes=chunks.length===1?chunks[0]:Buffer.concat(chunks,total);
    engine.close();
    callback(null,{buffer:bytes,engine});
  }
  engine.once('error',fail);
  engine.once('end',done);
  engine.on('data',collect);
  engine.end(input);
}
// A zero-length write participates in the same queue as ordinary data. This
// preserves the order of writes, explicit flushes, corking and end().
const flushMarkers=new WeakMap();
function streamInteger(name,value,min,max,option=true){
  numeric(name,value,min,max,option);
  if(!Number.isInteger(value))throw coded(RangeError(name+' must be an integer'),'ERR_OUT_OF_RANGE');
  return value;
}
const {NativeCodecStream}=require('./native-codec-stream.ts');

for (const method of ['brotliCompress', 'brotliDecompress', 'zstdCompress', 'zstdDecompress']) {
  const op='zlib.'+method;
  function withInfo(data,options){
    const input=codecBytes(data);
    // Like the native convenience job, a one-shot Zstd encoder knows the
    // complete source size. An explicit pledge always takes precedence.
    if(method==='zstdCompress'&&options.pledgedSrcSize===undefined)
      options={...options,pledgedSrcSize:input.byteLength};
    return {engine:new Codec(options),input};
  }
  out[method]=(data,options,callback)=>{
    if(typeof options==='function'){callback=options;options=undefined}
    validateCodecCallback(callback);
    if(options?.info){
      const {engine,input}=withInfo(data,options);
      return submitInfo(engine,input,callback);
    }
    submit(op,codecOptions(method,options??{}),data,callback);
  };
  class Codec extends Transform{
    #stream; #max; #pending; #resume; #ended=false; #finishing=false;
    #flushFlag; #finishFlag; #chunkSize; #remaining;
    static {
      // Keep synchronous access private to the convenience API. Calling it
      // on a live Transform would bypass queued writes and backpressure.
      out[method+'Sync']=(data,options)=>{
        if(options?.info){
          const {engine,input}=withInfo(data,options);
          if(input.length>engine.#remaining)throw coded(RangeError('codec input budget'),'EFBIG');
          try{
            const result=engine.#stream.finishSync(input,engine.#finishFlag);
            engine.bytesWritten=engine.#stream.bytesWritten;
            engine.#ended=true;
            return {buffer:buffer(result),engine};
          }catch(error){throw codecError(error,engine.#max)}
        }
        const {args,dict}=codecOptions(method,options??{});
        try{return buffer(taskSync(op,args,payload(data,dict)))}catch(e){throw codecError(e,args[1])}
      };
    }
    constructor(options){
      const {highWaterMark,readableHighWaterMark,
        writableHighWaterMark,signal,...codec}=options??{};
      super({highWaterMark,readableHighWaterMark,writableHighWaterMark});
      const {args,dict,flush,chunkSize}=codecOptions(method,codec);
      this.#flushFlag=flush;
      this.#finishFlag=args[5];
      this.#chunkSize=chunkSize;
      this.#max=args[1];
      this.#remaining=limit-args[2];
      this.#stream=new NativeCodecStream({method,resettable:true,level:args[0],maxOutputLength:this.#max,
        dictionary:dict,pledgedSrcSize:args[3],rejectGarbageAfterEnd:args[4],settings:args[6]});
      this.bytesWritten=0;
      if(signal!==undefined)addAbortSignal(signal,this);
    }
    // The native slot is released at final output even if the readable
    // side is still draining. Node keeps the logical handle until destroy.
    get _closed(){return this.#stream.closed&&!this.#finishing}
    reset(){
      if(this.destroyed||this._closed)throw coded(Error('zlib binding closed'),'ERR_ASSERTION');
      if(this.#finishing)return;
      // Only a write already submitted owns its current member. Reset the
      // next native write, including any data still corked in the Writable.
      this.#stream.reset();
      this.#ended=false;
    }
    flush(kind,callback){
      if(typeof kind==='function'){callback=kind;kind=undefined}
      if(callback!==undefined)validateCodecCallback(callback);
      const flag=kind===undefined?1:streamInteger('kind',kind,0,maxFlush(method),false);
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
      const marker=flushMarkers.get(chunk);
      this.#write(chunk,marker??this.#flushFlag,false,callback);
    }
    _flush(callback){
      this.#finishing=!this.#stream.closed;
      if(this.#ended){this.#stream.close();return callback()}
      this.#write(Buffer.alloc(0),this.#finishFlag,true,callback);
    }
    #write(chunk,flag,final,callback){
      if(this.#ended)return callback(coded(Error('write after finish'),'ERR_STREAM_WRITE_AFTER_END'));
      const length=chunk.byteLength;
      if(length>this.#remaining)return callback(coded(RangeError('codec input budget'),'EFBIG'));
      this.#pending=callback;
      // A reset during an in-flight FINISH must survive its completion.
      if(final||flag===2)this.#ended=true;
      this.#stream.write(chunk,flag,!final&&flag===2).then(value=>{
        if(this.#pending!==callback)return;
        this.#remaining-=length;
        this.bytesWritten=this.#stream.bytesWritten;
        if(final)this.#stream.close();
        this.#publish(buffer(value),0);
      },error=>{
        if(this.#pending!==callback)return;
        this.#pending=undefined;
        if(final)this.#finishing=false;
        if(error?.code==='ERR_TRAILING_JUNK_AFTER_STREAM_END')this.bytesWritten=this.#stream.bytesWritten;
        callback(codecError(error,this.#max));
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
    _destroy(error,callback){
      this.#finishing=false;
      this.#stream.close();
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
