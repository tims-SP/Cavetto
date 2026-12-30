// Spec: docs/specs/node-compat.md
class StatsBase {
 constructor(m,...numbers){
  if(typeof m==='number'||typeof m==='bigint'){
   const fields=['dev','mode','nlink','uid','gid','rdev','blksize','ino','size','blocks','atimeMs','mtimeMs','ctimeMs','birthtimeMs'];
   const values=[m,...numbers];
   m=Object.fromEntries(fields.map((key,index)=>[key,values[index]??0]));
   m.file=(Number(m.mode)&0o170000)===0o100000;
   m.directory=(Number(m.mode)&0o170000)===0o040000;
   m.symlink=(Number(m.mode)&0o170000)===0o120000;

  }
  Object.assign(this,m);
  this.mode=m.mode??(m.directory?0o40700:m.file?0o100600:0);
  // Native type predicates share one representation with legacy Stats.
   for(const key of ['file','directory','symlink','socket']){
     if(key in m)Object.defineProperty(this,key,{value:m[key],enumerable:false,writable:true,configurable:true});
   }
 }
 isFile(){return this.file}isDirectory(){return this.directory}isSymbolicLink(){return this.symlink}
 isBlockDevice(){return (Number(this.mode)&0o170000)===0o060000}
 isCharacterDevice(){return (Number(this.mode)&0o170000)===0o020000}
 isFIFO(){return (Number(this.mode)&0o170000)===0o010000}
 isSocket(){return this.socket===true||(Number(this.mode)&0o170000)===0o140000}
}
class Stats extends StatsBase {
 static fromMetadata(metadata,options){
   return options?.bigint===true?new BigIntStats(metadata):new Stats(metadata);
 }
}
class BigIntStats extends StatsBase {
 constructor(metadata,...values){
  super(metadata,...values);
  for(const [key,value] of Object.entries(this)){
    if(typeof value==='string'||typeof value==='number')this[key]=BigInt(value);
  }
  const positionalNs=(typeof metadata==='number'||typeof metadata==='bigint')&&values.length===13;
  for(const [i,time] of ['atime','mtime','ctime','birthtime'].entries()){
    if(positionalNs){
      this[time+'Ns']=this[time+'Ms'];
      this[time+'Ms']=this[time+'Ns']/1000000n;
    }else{
      this[time+'Ns']??=values[13+i]??(this[time+'Ms']??0n)*1000000n;
    }
  }
 }
}
// Dates are materialized on first access. Assigning one earlier must
// preserve that value and leave the numeric timestamp untouched.
for(const proto of [Stats.prototype,BigIntStats.prototype])for(const key of ['atime','mtime','ctime','birthtime']){
 function cache(value){
   Object.defineProperty(this,key,{value,enumerable:true,writable:true,configurable:true});
   return value;
 }
 Object.defineProperty(proto,key,{enumerable:true,configurable:true,
   get(){return cache.call(this,new Date(Math.round(Number(this[key+'Ms']))))},set:cache});
}
Object.defineProperty(Stats,'name',{value:'Stats',configurable:true});
Object.defineProperty(BigIntStats,'name',{value:'BigIntStats',configurable:true});
let statsWarned=false;
function LegacyStats(...args){
 if(!statsWarned){
   statsWarned=true;
   process.emitWarning('fs.Stats constructor is deprecated.','DeprecationWarning','DEP0180');
 }
 return new Stats(...(args.length?args:[0]));
}
LegacyStats.prototype=Stats.prototype;
module.exports={Stats,BigIntStats,LegacyStats};
