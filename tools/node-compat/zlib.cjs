// One existing portable streaming codec for native and WASI/Web.
const zlib=require('browserify-zlib');
const crc=require('pako/lib/zlib/crc32');
const {Buffer}=require('buffer');
function crc32(data,value=0){
 if(typeof data==='string')data=Buffer.from(data);
 if(!ArrayBuffer.isView(data))throw Object.assign(TypeError('invalid CRC32 data'),{code:'ERR_INVALID_ARG_TYPE'});
 if(typeof value!=='number')throw Object.assign(TypeError('invalid CRC32 value'),{code:'ERR_INVALID_ARG_TYPE'});
 if(!Number.isInteger(value)||value<0||value>0xffffffff)throw Object.assign(RangeError('CRC32 out of range'),{code:'ERR_OUT_OF_RANGE'});
 const a=Buffer.from(data.buffer,data.byteOffset,data.byteLength);
 return crc(value,a,a.length,0)>>>0;
}
module.exports={...zlib,crc32};
