// Spec: docs/specs/node-compat.md
// Shared by native descriptors and explicitly transferred worker handles.
// Keep this argument normalization independent of the native task bridge.
const {Buffer}=require('buffer');
const {rawBytes}=require('./buffer-read.ts');
const {validateOffsetLengthWrite}=require('./fs-range.cjs');
const MAX=8*1024*1024;
const fail=(message,code='ERR_INVALID_ARG_TYPE')=>Object.assign(TypeError(message),{code});
const rangeError=(name,suffix,received)=>Object.assign(RangeError('The value of "'+name+'" is out of range. '+suffix+' Received '+received),{code:'ERR_OUT_OF_RANGE'});
const pos=v=>v===undefined||v===null||v===-1?null:(Number.isSafeInteger(v)&&v>=0?v:(()=>{throw fail('invalid file position','ERR_OUT_OF_RANGE')})());
function view(v){
 if(!ArrayBuffer.isView(v))throw fail('The "buffer" argument must be a Buffer or ArrayBufferView');
 // Bind both the byte budget and the IO to the view's internal range.
 const bytes=rawBytes(v);
 return Buffer.from(bytes.buffer,bytes.byteOffset,bytes.byteLength);
}
function checkRange(b,offset,length){
 if(!Number.isSafeInteger(offset)||!Number.isSafeInteger(length)||offset<0||length<0||offset>b.length||length>b.length-offset||length>MAX)throw fail('invalid buffer range','ERR_OUT_OF_RANGE');
}
function writeArgs(data,offset,length,position){
 if(typeof data==='string'){
  if(typeof offset==='string')offset=undefined;
  if(typeof length==='string'&&length.toLowerCase()==='hex'&&data.length%2)
    throw fail("The argument 'encoding' is invalid for data of length "+data.length+". Received '"+length+"'",'ERR_INVALID_ARG_VALUE');
  const bytes=Buffer.from(data,typeof length==='string'?length:'utf8');checkRange(bytes,0,bytes.length);return {buffer:data,bytes,position:pos(offset)}}
 if(offset&&typeof offset==='object'){const o=offset;offset=o.offset;length=o.length;position=o.position}
 if(!ArrayBuffer.isView(data))throw fail('The "buffer" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received '+require('./argument-errors.ts').received(data));
 const bytes=view(data);
 if(offset===undefined||offset===null)offset=0;
 else if(typeof offset!=='number')throw fail('The "offset" argument must be of type number. Received '+require('./argument-errors.ts').received(offset));
 else if(!Number.isInteger(offset))throw rangeError('offset','It must be an integer.',offset);
 else if(offset<0||offset>Number.MAX_SAFE_INTEGER)throw rangeError('offset','It must be >= 0 && <= '+Number.MAX_SAFE_INTEGER+'.',offset);
 if(typeof length!=='number')length=bytes.length-offset;
 validateOffsetLengthWrite(offset,length,bytes.length);
 checkRange(bytes,offset,length);
 return {buffer:data,bytes:bytes.subarray(offset,offset+length),position:pos(position)};
}

function readvBuf(buffers){
 const error=()=>fail('The "buffers" argument must be an ArrayBufferView[]. Received '+require('./argument-errors.ts').received(buffers));
 if(!Array.isArray(buffers))throw error();
 const length=buffers.length;
 if(!Number.isSafeInteger(length)||length<0||length>0xffffffff)throw error();
 const views=[];
 let total=0;
 for(let i=0;i<length;i++){
  if(!(i in buffers))throw error();
  const b=buffers[i];
  if(!ArrayBuffer.isView(b))throw error();
  const bytes=view(b);
  total+=bytes.length;
  if(total>MAX)throw fail('vector byte budget','ERR_OUT_OF_RANGE');
  // Retain one entry even for an all-empty vector to preserve fd checks.
  if(bytes.length||i===0)views.push(bytes);
 }
 checkVector(views,total);
 return {views,length:total};
}
// The private views have fixed extents. A later array getter or an in-flight
// transfer can invalidate one. Do not pad a write or shift a read into the
// next buffer, even on a short read.
function checkVector(views,expected){
 let available=0;
 for(let i=0;i<views.length;i++)available+=views[i].length;
 if(available!==expected)throw fail('A vector buffer was detached or resized','ERR_INVALID_STATE');
}
function scatter(data,views,length){
 checkVector(views,length);
 let n=0;
 for(const b of views){
  if(n>=data.length)break;
  const k=Math.min(b.length,data.length-n);
  b.set(data.subarray(n,n+k));
  n+=k;
 }
 return n;
}

function streamDestroyed(method){
 return Object.assign(Error('Cannot call '+method+' after a stream was destroyed'),{code:'ERR_STREAM_DESTROYED'});
}
function checkStreamWrite(method,destroyed,written,requested,retries){
 if(destroyed)throw streamDestroyed(method);
 if(!Number.isSafeInteger(written)||written<0||written>requested)throw fail('invalid write count','EIO');
 if(written)return 0;
 if(++retries>5)throw Object.assign(Error(method+' failed'),
   {name:'SystemError',code:'ERR_SYSTEM_ERROR',info:method+' failed'});
 return retries;
}

const encoding=o=>typeof o==='string'?o:o?.encoding;
function checkSize(length){
 if(length>MAX)throw Object.assign(Error('file budget'),{code:'EFBIG'});
}
function toBytes(d,o){
 const bytes=typeof d==='string'?Buffer.from(d,encoding(o)||'utf8'):view(d);
 checkSize(bytes.length);
 return bytes;
}
async function gatherBytes(data,o,abort){
 const signal=o?.signal;abort(signal);
 if(typeof data==='string')return toBytes(data,o);
 // A delayed open (including flush) may truncate a destination. Keep a
 // bounded copy before the first await can let the caller transfer a view.
 if(ArrayBuffer.isView(data))return Buffer.from(toBytes(data,o));
 if(!data||!(data[Symbol.asyncIterator]||data[Symbol.iterator]))throw Object.assign(TypeError('invalid file data'),{code:'ERR_INVALID_ARG_TYPE'});
 const chunks=[];let length=0;
 for await(const chunk of data){
   abort(signal);
   const text=typeof chunk==='string';
   if(!text&&!ArrayBuffer.isView(chunk))throw Object.assign(TypeError('invalid file chunk'),{code:'ERR_INVALID_ARG_TYPE'});
   const b=toBytes(chunk,o);
   if(!b.length)continue;
   length+=b.length;
   checkSize(length);
   // toBytes aliases views. Snapshot their exact bytes before the next yield can refill them.
   chunks.push(text?b:Buffer.from(b));
 }
 abort(signal);return Buffer.concat(chunks,length);
}

module.exports={MAX,fail,rangeError,pos,view,writeArgs,readvBuf,scatter,encoding,toBytes,gatherBytes,streamDestroyed,checkStreamWrite};
