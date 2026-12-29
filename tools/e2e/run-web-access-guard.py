#!/usr/bin/env python3
"""Actual browser storage guard checks; no product VM or permission UI claim."""
import importlib.util
from pathlib import Path
spec=importlib.util.spec_from_file_location('storage',Path(__file__).with_name('run-web-storage.py'))
storage=importlib.util.module_from_spec(spec)
spec.loader.exec_module(storage)
storage.SCENARIO=r'''async () => {
 const {openLibrary}=await import('/library.js');
 const library=await openLibrary('guard-test');
 const key='builtin-access.json', initial={version:1};
 const require=(value,message)=>{if(!value)throw Error(message);};
 async function rejected(fn){try{await fn();}catch(error){return error;}throw Error('unexpected success');}
 await library.compareAndStore(key,undefined,initial,8192);
 for(const guard of [()=>false,async()=>true,async()=>{throw Error('async guard');}]){
  await rejected(()=>library.compareAndStore(key,initial,{version:2},8192,guard));
  require(JSON.stringify(await library.read(key))===JSON.stringify(initial),'guard changed committed state');
 }
 await library.compareAndStore(key,initial,{version:3},8192,()=>true);
 require((await library.read(key)).version===3,'synchronous accepted guard failed');
 await library.storeBoard([],[]);
 const details=[];
 if(library.backend==='OPFS'){
  const root=await (await navigator.storage.getDirectory()).getDirectoryHandle('cavetto-foundation-guard-test');
  const dir=await (await root.getDirectoryHandle('system')).getDirectoryHandle('presentation');
  await dir.removeEntry(key);
  const original=FileSystemFileHandle.prototype.createWritable;
  for(const phase of ['create','write']){
   let valid=true;
   FileSystemFileHandle.prototype.createWritable=async function(...args){
    const writer=await original.apply(this,args);
    if(this.name!==key)return writer;
    if(phase==='create')valid=false;
    return new Proxy(writer,{get(target,property){const value=Reflect.get(target,property);if(property==='write')return async(...items)=>{await value.apply(target,items);valid=false;};return typeof value==='function'?value.bind(target):value;}});
   };
   try{await rejected(()=>library.compareAndStore(key,undefined,{version:4},8192,()=>valid));}
   finally{FileSystemFileHandle.prototype.createWritable=original;}
   require(await library.read(key)===undefined,'aborted first write left a file');details.push(phase+' revoke aborts and removes new name');
  }
  const remove=FileSystemDirectoryHandle.prototype.removeEntry;
  let valid=true;
  FileSystemFileHandle.prototype.createWritable=async function(...args){const writer=await original.apply(this,args);if(this.name===key)valid=false;return writer;};
  FileSystemDirectoryHandle.prototype.removeEntry=async function(name,...args){if(name===key)throw Error('injected cleanup failure');return remove.call(this,name,...args);};
  try{
   const error=await rejected(()=>library.compareAndStore(key,undefined,{version:5},8192,()=>valid));
   require(error.cleanupIncomplete===true && error.cause?.message==='Operation scope expired','cleanup failure lost original scope diagnostic');
   require(error.cleanupFailures.some(item=>item.step==='remove'),'missing cleanup step');
   details.push('cleanup failure explicitly reports possible residual name');
  }finally{FileSystemFileHandle.prototype.createWritable=original;FileSystemDirectoryHandle.prototype.removeEntry=remove;await dir.removeEntry(key);}
 }
 await library.store(key,{allowed:true});
 const authority={key,limit:8192,condition:policy=>policy?.allowed===true};
 await library.compareAndStoreAuthorized('board.json',[],['first'],524288,()=>true,authority);
 await library.store(key,{allowed:false});
 await rejected(()=>library.compareAndStoreAuthorized('board.json',['first'],['unauthorized'],524288,()=>true,authority));
 require(JSON.stringify(await library.read('board.json'))==='["first"]','denied authority changed target');
 await library.store(key,{allowed:true});
 for(const condition of [()=>false,async()=>true]){
  await rejected(()=>library.compareAndStoreAuthorized('board.json',['first'],['unauthorized'],524288,()=>true,{...authority,condition}));
  require(JSON.stringify(await library.read('board.json'))==='["first"]','non-true authority changed target');
 }
 details.push('policy and target CAS checked in one backend critical section');
 const exported=new TextEncoder().encode('complete source excerpt\nSource revision: '+ 'a'.repeat(64)+'\n');
 const hash=Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',exported)),x=>x.toString(16).padStart(2,'0')).join('');
 const record={bytes:exported,sha256:hash,file:'Documents/excerpt-guard.txt',name:'excerpt-guard.txt'};
 let current=true;
 const saveAuthority={...authority,scopeGuard:()=>current};
 const save=()=>navigator.locks ? navigator.locks.request(library.lock,()=>library.saveAuthorized('Documents',record,()=>{},saveAuthority))
  : library.saveAuthorized('Documents',record,()=>{},saveAuthority);
 await library.store(key,{allowed:false});
 let denied;try{denied=await save();}catch{denied={status:'failed'};}require(denied.status==='failed','denied save admitted');require(!(await library.list()).includes(record.file),'denied save created public file');
 await library.store(key,{allowed:true});
 const result=await save();require(result.status==='saved' && result.sha256===hash,'authorized save was not verified');
 const conflict=await save();require(conflict.status==='conflict','existing exported bytes replaced');
 if(library.backend==='OPFS'){
  const original=FileSystemFileHandle.prototype.createWritable;
  record.file='Documents/excerpt-expired.txt';record.name='excerpt-expired.txt';
  FileSystemFileHandle.prototype.createWritable=async function(...args){
   const writer=await original.apply(this,args);
   if(!this.name.startsWith('.cavetto-'))return writer;
   return new Proxy(writer,{get(target,property){const value=Reflect.get(target,property);if(property==='close')return async()=>{await value.call(target);current=false;};return typeof value==='function'?value.bind(target):value;}});
  };
  try{const result=await save();require(result.status==='failed','expired source save was not rejected');require(!(await library.list()).includes(record.file),'expired source save published bytes');}
  finally{FileSystemFileHandle.prototype.createWritable=original;}
  const move=Object.getOwnPropertyDescriptor(FileSystemFileHandle.prototype,'move');
  Object.defineProperty(FileSystemFileHandle.prototype,'move',{configurable:true,value:undefined});
  current=true;record.file='Documents/excerpt-fallback-expired.txt';record.name='excerpt-fallback-expired.txt';
  FileSystemFileHandle.prototype.createWritable=async function(...args){
   const writer=await original.apply(this,args);
   if(this.name!==record.name)return writer;
   return new Proxy(writer,{get(target,property){const value=Reflect.get(target,property);if(property==='write')return async(...items)=>{await value.apply(target,items);current=false;};return typeof value==='function'?value.bind(target):value;}});
  };
  try{const result=await save();require(result.status==='failed','expired fallback save was not rejected');require(!(await library.list()).includes(record.file),'expired fallback left public bytes');}
  finally{FileSystemFileHandle.prototype.createWritable=original;if(move)Object.defineProperty(FileSystemFileHandle.prototype,'move',move);else delete FileSystemFileHandle.prototype.move;}
  details.push('source scope expires after staging before public publication');
 }
 details.push('authorized Files save verifies complete bytes and preserves conflict');
 library.close?.();return {backend:library.backend,checks:'legacy CAS, Board validation, false/Promise zero-write, exact true',details};
}'''
if __name__=='__main__':storage.main()
