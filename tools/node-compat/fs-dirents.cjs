// Spec: docs/specs/node-compat.md
'use strict';
const {received}=require('./argument-errors.ts');
const {Buffer}=require('node:buffer');
function invalidPath(value){
 return Object.assign(TypeError('The "path" argument must be of type string or an instance of Buffer. Received '+received(value)),{code:'ERR_INVALID_ARG_TYPE'});
}
function checkPath(value){
 if(typeof value==='string'||Buffer.isBuffer(value))return value;
 throw invalidPath(value);
}
function joinPath(parent,leaf){
 const base=Buffer.isBuffer(parent)?parent:Buffer.from(parent);
 const bytes=Buffer.isBuffer(leaf)?leaf:Buffer.from(leaf);
 const slash=base.length&&base[base.length-1]===47;
 return Buffer.concat(slash?[base,bytes]:[base,Buffer.from('/'),bytes]);
}
function createDirents(fs,Dirent){
 function getDirent(parent,leaf,type,cb,encode,lookup=parent){
  let name,path,dirent;
  try{
   checkPath(parent);
   checkPath(leaf);
   name=encode?encode(leaf):leaf;
   if(type!==0)dirent=new Dirent(name,type,parent);
   else path=joinPath(checkPath(lookup),leaf);
  }catch(error){
   if(cb)return cb(error);
   throw error;
  }
  if(dirent)return cb?cb(null,dirent):dirent;
  if(!cb)return new Dirent(fs.lstatSync(path),parent,name);
  fs.lstat(path,(error,metadata)=>{
   if(error)return cb(error);
   cb(null,new Dirent(metadata,parent,name));
  });
 }
 function getDirents(parent,[names,types],cb,encode,lookup=parent){
  if(!cb)return names.map((leaf,i)=>getDirent(parent,leaf,types[i],null,encode,lookup));
  const result=new Array(names.length);
  let remaining=names.length,done=false;
  if(!remaining)return cb(null,result);
  for(let i=0;i<names.length&&!done;i++){
   getDirent(parent,names[i],types[i],(error,entry)=>{
    if(done)return;
    if(error){done=true;return cb(error)}
    result[i]=entry;
    if(--remaining===0)cb(null,result);
   },encode,lookup);
  }
 }
 return {getDirent,getDirents};
}
module.exports={createDirents,joinPath};
