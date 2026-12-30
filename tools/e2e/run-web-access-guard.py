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
 const saveAuthority={...authority,scopeGuard:()=>true};
 const save=()=>navigator.locks ? navigator.locks.request(library.lock,()=>library.saveAuthorized('Documents',record,()=>{},saveAuthority))
  : library.saveAuthorized('Documents',record,()=>{},saveAuthority);
 await library.store(key,{allowed:false});
 let denied;try{denied=await save();}catch{denied={status:'failed'};}require(denied.status==='failed','denied save admitted');require(!(await library.list()).includes(record.file),'denied save created public file');
 await library.store(key,{allowed:true});
 const result=await save();require(result.status==='saved' && result.sha256===hash,'authorized save was not verified');
 const conflict=await save();require(conflict.status==='conflict','existing exported bytes replaced');
 if(library.backend==='OPFS'){
  const proto = FileSystemFileHandle.prototype;
  const original = proto.createWritable;
  const root = await (await navigator.storage.getDirectory()).getDirectoryHandle("cavetto-foundation-guard-test");
  const docs = await (await root.getDirectoryHandle("home")).getDirectoryHandle("Documents");
  const originalName = record.name;
  async function entries() {
    const names = [];
    for await (const name of docs.keys()) names.push(name);
    return names.sort();
  }
  async function verifyBytes(name) {
    const file = await (await docs.getFileHandle(name)).getFile();
    const actual = new Uint8Array(await file.arrayBuffer());
    require(actual.length === exported.length && actual.every((byte, i) => byte === exported[i]),
      "exported bytes changed");
  }
  async function expireAfter(phase, name) {
    const before = await entries();
    require(!before.includes(name) && !before.some(n => n.startsWith(".cavetto-")), "unexpected prior export");
    record.name = name;
    record.file = "Documents/" + name;
    let expired = 0, denials = 0;
    const guard = saveAuthority.scopeGuard;
    saveAuthority.scopeGuard = () => {
      if (expired) denials++;
      return expired === 0;
    };
    // The staging directory is hidden. Its file has the final name.
    proto.createWritable = async function(...args) {
      const writer = await original.apply(this, args);
      if (this.name === name) {
        const complete = writer[phase].bind(writer);
        writer[phase] = async (...items) => {
          await complete(...items);
          expired++;
        };
      }
      return writer;
    };
    try {
      const failed = await save();
      require(expired === 1 && denials === 1, phase + " did not trigger a scope denial");
      require(failed.status === "failed", "expired source save was not rejected");
      require(!(await library.list()).includes(record.file), "expired source save published bytes");
      require(JSON.stringify(await entries()) === JSON.stringify(before), "failed save left an entry");
      await verifyBytes(originalName);
    } finally {
      proto.createWritable = original;
      saveAuthority.scopeGuard = guard;
    }
    const retry = await save();
    require(retry.status === "saved" && retry.sha256 === hash, "same-name retry failed");
    require(JSON.stringify(await entries()) === JSON.stringify([...before, name].sort()), "unexpected entry after retry");
    await verifyBytes(name);
    await verifyBytes(originalName);
    details.push(phase + " revoked once, scope denied once, no residue, original and same-name retry verified");
  }
  const move = Object.getOwnPropertyDescriptor(proto, "move");
  const canMove = typeof proto.move === "function";
  if (canMove) {
    await expireAfter("close", "excerpt-expired.txt");
    details.push("source scope expires after staging before public publication");
  } else {
    details.push("OPFS move unavailable, fallback only");
  }
  if (canMove) Object.defineProperty(proto, "move", {configurable:true, value:undefined});
  try {
    await expireAfter("write", "excerpt-fallback-expired.txt");
  } finally {
    if (move) Object.defineProperty(proto, "move", move);
    else if (canMove) delete proto.move;
  }
 }
 details.push('authorized Files save verifies complete bytes and preserves conflict');
 library.close?.();return {backend:library.backend,checks:'legacy CAS, Board validation, false/Promise zero-write, exact true',details};
}'''
if __name__=='__main__':storage.main()
