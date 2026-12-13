// Native acceleration is a provider change, not a second Node API. Web keeps
// the same portable codec. Stateful streams still use browserify-zlib.
const portable=require('./zlib.cjs'),{taskSync,taskAsync}=require('./bridge.cjs'),{Buffer}=require('buffer');
const out={...portable};
const input=data=>typeof data==='string'?Buffer.from(data):ArrayBuffer.isView(data)?Buffer.from(data.buffer,data.byteOffset,data.byteLength):data instanceof ArrayBuffer?Buffer.from(data):(()=>{throw Object.assign(TypeError('invalid compression input'),{code:'ERR_INVALID_ARG_TYPE'})})();
function opts(o){
 const level=o?.level??-1,max=o?.maxOutputLength??8*1024*1024;
 if(typeof level!=='number'||typeof max!=='number')throw Object.assign(TypeError('invalid compression options'),{code:'ERR_INVALID_ARG_TYPE'});
 if(!Number.isInteger(level)||level<-1||level>9||!Number.isSafeInteger(max)||max<1)throw Object.assign(RangeError('compression options out of range'),{code:'ERR_OUT_OF_RANGE'});
 return [level,Math.min(max,8*1024*1024)];
}
function supported(o){return !o||Object.keys(o).every(k=>k==='level'||k==='maxOutputLength')}
const buffer=v=>Buffer.from(v.buffer,v.byteOffset,v.byteLength);
function bytes(d){const v=input(d);if(v.length>8*1024*1024)throw Object.assign(RangeError('codec input budget'),{code:'EFBIG'});return v}
for(const k of ['gzip','gunzip','deflate','inflate','deflateRaw','inflateRaw','unzip']){
 out[k+'Sync']=(d,o)=>{if(!supported(o))return portable[k+'Sync'](d,o);return buffer(taskSync('zlib.'+k,opts(o),bytes(d)))};
 out[k]=(d,o,cb)=>{if(typeof o==='function'){cb=o;o={}}if(typeof cb!=='function')throw TypeError('callback required');if(!supported(o))return portable[k](d,o,cb);taskAsync('zlib.'+k,opts(o),bytes(d)).then(v=>cb(null,buffer(v)),cb)};
}
module.exports=out;
