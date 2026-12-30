// Spec: docs/specs/node-compat.md
// Shared by native descriptors and transferred FileHandles. Keep argument
// validation independent of the application-only task and descriptor tables.
const {Buffer}=require('buffer');
const {validateOffsetLengthRead}=require('./fs-range.cjs');
const {MAX,fail,rangeError,view}=require('./fs-write-args.cjs');

function readPosition(value){
 if(value==null||value===-1||value===-1n)return null;
 if(typeof value!=='number'&&typeof value!=='bigint')throw fail('The "position" argument must be of type bigint or integer. Received '+require('./argument-errors.ts').received(value));
 // The native provider carries file offsets as exact JSON integers.
 if(typeof value==='number'&&!Number.isInteger(value))throw rangeError('position','It must be an integer.',value);
 if(value<0||value>Number.MAX_SAFE_INTEGER)throw rangeError('position','It must be >= -1 && <= '+Number.MAX_SAFE_INTEGER+'.',value);
 return Number(value);
}
function readArgs(buffer,offset,length,position){
 if(buffer&&typeof buffer==='object'&&!ArrayBuffer.isView(buffer)){const o=buffer;buffer=o.buffer===undefined?Buffer.alloc(16384):o.buffer===null?o:o.buffer;offset=o.offset;length=o.length;position=o.position}
 else if(offset&&typeof offset==='object'){const o=offset;offset=o.offset;length=o.length;position=o.position}
 if(!ArrayBuffer.isView(buffer))throw fail('The "buffer" argument must be an instance of Buffer, TypedArray, or DataView. Received '+require('./argument-errors.ts').received(buffer));
 const bytes=view(buffer);
 offset??=0;
 if(typeof offset!=='number')throw fail('The "offset" argument must be of type number. Received '+require('./argument-errors.ts').received(offset));
 if(!Number.isInteger(offset))throw rangeError('offset','It must be an integer.',offset);
 if(offset<0||offset>Number.MAX_SAFE_INTEGER)throw rangeError('offset','It must be >= 0 && <= '+Number.MAX_SAFE_INTEGER+'.',offset);
 length=Number(length??bytes.length-offset);
 if(!Number.isInteger(length))throw rangeError('length','It must be an integer.',length);
 if(length<0)throw rangeError('length','It must be >= 0.',length);
 if(!bytes.length&&length>0)throw fail("The argument 'buffer' is empty and cannot be written. Received "+require('util').inspect(buffer),'ERR_INVALID_ARG_VALUE');
 validateOffsetLengthRead(offset,length,bytes.length);
 if(length>MAX)throw rangeError('length','It must be <= '+Math.min(MAX,Math.max(bytes.length-offset,0))+'.',length);
 return {buffer,bytes,offset,length,position:readPosition(position)};
}
module.exports={readArgs};
