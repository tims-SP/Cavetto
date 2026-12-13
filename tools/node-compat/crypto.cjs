const {Buffer}=require('buffer'),{rpc}=require('./bridge.cjs');
const bytes=(v,enc)=>typeof v==='string'?Buffer.from(v,enc):ArrayBuffer.isView(v)?Buffer.from(v.buffer,v.byteOffset,v.byteLength):Buffer.from(v);
const array=v=>Array.from(bytes(v));
const ab=v=>{let u=Uint8Array.from(v);return u.buffer};
const algo=a=>typeof a==='string'?a:a.name;
function hash(kind,key){const chunks=[];return {update(v,enc){chunks.push(Buffer.from(bytes(v,enc)));return this},digest(enc){const data=Array.from(Buffer.concat(chunks));const b=Buffer.from(key===undefined?rpc('hash',kind,data):rpc('hmac',kind,array(key),data));return enc?b.toString(enc):b}}}
function randomBytes(n,cb){let b=Buffer.from(rpc('random',n));if(cb)queueMicrotask(()=>cb(null,b));else return b}
function randomUUID(){const b=randomBytes(16);b[6]=(b[6]&15)|64;b[8]=(b[8]&63)|128;const s=b.toString('hex');return [s.slice(0,8),s.slice(8,12),s.slice(12,16),s.slice(16,20),s.slice(20)].join('-')}
const subtle={async digest(a,v){return ab(rpc('hash',algo(a),array(v)))},async importKey(fmt,v,a){if(fmt!=='raw')throw Error('ENOTSUP');return {bytes:Buffer.from(bytes(v)),algorithm:a}},async sign(a,k,v){return ab(rpc('hmac',typeof k.algorithm.hash==='string'?k.algorithm.hash:k.algorithm.hash.name,array(k.bytes),array(v)))},async deriveBits(p,k,n){return ab(rpc('pbkdf2',array(k.bytes),array(p.salt),p.iterations,n/8,algo(p.hash)))}};
const webcrypto={subtle,getRandomValues(v){v.set(randomBytes(v.byteLength));return v},randomUUID};
module.exports={createHash:a=>hash(a),createHmac:(a,k)=>hash(a,k),randomBytes,randomUUID,webcrypto,getRandomValues:webcrypto.getRandomValues,pbkdf2Sync:(k,s,i,n,a)=>Buffer.from(rpc('pbkdf2',array(k),array(s),i,n,a)),timingSafeEqual(a,b){if(a.length!==b.length)throw Error('length mismatch');let x=0;for(let i=0;i<a.length;i++)x|=a[i]^b[i];return x===0}};
