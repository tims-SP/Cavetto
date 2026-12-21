// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-wasi-descriptors-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
function run(version){
  const fs=process.getBuiltinModule("fs");
  const fd=fs.openSync("sample-"+version,"w+");
  const {WASI}=process.getBuiltinModule("wasi");
  const memory=new WebAssembly.Memory({initial:1});
  const wasi=new WASI({version,stdin:fd,returnOnExit:true});
  wasi.initialize({exports:{memory}});
  const imports=wasi.wasiImport;
  let cursor=0;
  const alloc=(bytes,align=8)=>{const p=(cursor+align-1)&~(align-1);cursor=p+bytes;return p;};
  const view=()=>new DataView(memory.buffer);
  const u8=()=>new Uint8Array(memory.buffer);
  const out=[];
  const rec=(name,value)=>out.push([name,typeof value==="bigint"?value.toString():value]);
  const hex=(p,n)=>{const a=u8().subarray(p,p+n);let s="";for(const b of a)s+=b.toString(16).padStart(2,"0");return s;};
  const iov=(pairs)=>{const base=alloc(pairs.length*8);const v=view();pairs.forEach(([p,l],i)=>{v.setUint32(base+i*8,p,true);v.setUint32(base+i*8+4,l,true);});return base;};
  const nread=alloc(8);
  const nwritten=alloc(8);
  const filestat=alloc(64);
  const newoffset=alloc(16);

  {
    const a=fs.openSync("a-"+version,"w+"),b=fs.openSync("b-"+version,"w+"),w=new WASI({version,stdin:a,stdout:b});
    w.initialize({exports:{memory}});
    const i=w.wasiImport;
    rec("alloc.zero",i.fd_allocate(0,0n,0n));
    rec("alloc.zero.offset",i.fd_tell(0,newoffset));
    rec("alloc.zero.tell",view().getBigUint64(newoffset,true));
    fs.writeSync(a,Buffer.from("abc"));
    rec("grow.alloc",i.fd_allocate(0,4n,12n));
    rec("grow.tell",i.fd_tell(0,newoffset));
    rec("grow.tell.value",view().getBigUint64(newoffset,true));
    rec("grow.size",i.fd_filestat_get(0,filestat));
    rec("grow.size.value",view().getBigUint64(filestat+32,true));
    rec("alloc.shrink",i.fd_allocate(0,0n,1n));
    rec("alloc.negative",i.fd_allocate(0,-1n,0n));
    rec("alloc.shrink.tell",i.fd_tell(0,newoffset));
    rec("alloc.shrink.tell.value",view().getBigUint64(newoffset,true));
    for(let advice=0;advice<=6;advice++)rec("advise."+advice,i.fd_advise(0,0n,4n,advice));
    rec("advise.badfd",i.fd_advise(99,0n,4n,0));
    rec("allocate.badfd",i.fd_allocate(99,0n,1n));
    rec("times.badfd",i.fd_filestat_set_times(99,0n,0n,0));
    fs.futimesSync(a,100,200);
    rec("times.atime",i.fd_filestat_set_times(0,3001000000n,0n,1));
    rec("times.atime.stat",i.fd_filestat_get(0,filestat));
    rec("times.atime.atime",view().getBigUint64(filestat+40,true));
    rec("times.atime.mtime",view().getBigUint64(filestat+48,true));
    rec("times.conflict",i.fd_filestat_set_times(0,3001000000n,4002000000n,3));
    rec("times.conflict12",i.fd_filestat_set_times(0,3001000000n,4002000000n,12));
    const nowBefore=Math.floor(Date.now()/1000);
    rec("times.mtime.now",i.fd_filestat_set_times(0,0n,0n,8));
    const nowAfter=Math.floor(Date.now()/1000);
    rec("times.mtime.now.stat",i.fd_filestat_get(0,filestat));
    const atimeAfter=view().getBigUint64(filestat+40,true),mtimeAfter=view().getBigUint64(filestat+48,true);
    rec("times.mtime.now.atime.preserved",atimeAfter===3000000000n);
    rec("times.mtime.now.mtime.inrange",mtimeAfter>=BigInt(nowBefore)*1000000000n&&mtimeAfter<=BigInt(nowAfter)*1000000000n);
    rec("renumber.unknown.self",i.fd_renumber(99,99));
    rec("renumber.self",i.fd_renumber(0,0));
    rec("renumber.badtarget",i.fd_renumber(0,99));
    rec("renumber.badsource",i.fd_renumber(99,1));
    rec("renumber.move",i.fd_renumber(0,1));
    rec("renumber.tell1",i.fd_tell(1,newoffset));
    rec("renumber.tell1.value",view().getBigUint64(newoffset,true));
    rec("renumber.tell0",i.fd_tell(0,newoffset));
    const pread16=alloc(16);u8().fill(0,pread16,pread16+16);
    const pread16iov=iov([[pread16,16]]);
    rec("renumber.pread",i.fd_pread(1,pread16iov,1,0n,nread));
    rec("renumber.pread.n",view().getUint32(nread,true));
    rec("renumber.pread.data",hex(pread16,16));
    let replaced;
    try{fs.fstatSync(b)}catch(error){replaced=error.code}
    rec("renumber.replaced",replaced);
    fs.closeSync(a);
  }

  rec("memory.initial",memory.buffer.byteLength);
  const seed="abcdefghij";
  const seedPtr=alloc(seed.length);
  u8().set(Buffer.from(seed),seedPtr);
  const seedIov=iov([[seedPtr,seed.length]]);
  rec("fd_write.seed",imports.fd_write(0,seedIov,1,nwritten));
  rec("fd_write.seed.n",view().getUint32(nwritten,true));

  rec("fd_filestat_get.0",imports.fd_filestat_get(0,filestat));
  const native=fs.fstatSync(fd,{bigint:true});
  const fields=["dev","ino",null,"nlink","size","atimeNs","mtimeNs","ctimeNs"];
  fields.forEach((key,index)=>{
    const ptr=filestat+index*8;
    rec("stat."+(key||"type"),key?view().getBigUint64(ptr,true)===native[key]:view().getUint8(ptr)===4);
  });
  rec("fd_tell.start",imports.fd_tell(0,newoffset));
  rec("fd_tell.start.value",view().getBigUint64(newoffset,true));
  rec("fd_seek.set",imports.fd_seek(0,BigInt(3),0,newoffset));
  rec("fd_seek.set.value",view().getBigUint64(newoffset,true));
  rec("fd_seek.cur",imports.fd_seek(0,BigInt(2),1,newoffset));
  rec("fd_seek.cur.value",view().getBigUint64(newoffset,true));
  rec("fd_seek.end",imports.fd_seek(0,BigInt(0),2,newoffset));
  rec("fd_seek.end.value",view().getBigUint64(newoffset,true));
  rec("fd_seek.back",imports.fd_seek(0,BigInt(4),0,newoffset));
  rec("fd_seek.back.value",view().getBigUint64(newoffset,true));

  const preadBufA=alloc(8);
  const preadBufB=alloc(8);
  u8().fill(0,preadBufA,preadBufA+8);
  u8().fill(0,preadBufB,preadBufB+8);
  const preadIov=iov([[preadBufA,3],[preadBufB,4]]);
  rec("fd_pread",imports.fd_pread(0,preadIov,2,BigInt(1),nread));
  rec("fd_pread.n",view().getUint32(nread,true));
  rec("fd_pread.data",hex(preadBufA,3)+hex(preadBufB,4));
  rec("fd_tell.after_pread",imports.fd_tell(0,newoffset));
  rec("fd_tell.after_pread.value",view().getBigUint64(newoffset,true));

  const pwriteBufA=alloc(8);
  const pwriteBufB=alloc(8);
  u8().set(Buffer.from("XY"),pwriteBufA);
  u8().set(Buffer.from("Z123"),pwriteBufB);
  const pwriteIov=iov([[pwriteBufA,2],[pwriteBufB,4]]);
  rec("fd_pwrite",imports.fd_pwrite(0,pwriteIov,2,BigInt(2),nwritten));
  rec("fd_pwrite.n",view().getUint32(nwritten,true));
  rec("fd_tell.after_pwrite",imports.fd_tell(0,newoffset));
  rec("fd_tell.after_pwrite.value",view().getBigUint64(newoffset,true));

  rec("fd_seek.zero",imports.fd_seek(0,BigInt(0),0,newoffset));
  const readAll=alloc(32);
  const readAllIov=iov([[readAll,32]]);
  rec("fd_read.all",imports.fd_read(0,readAllIov,1,nread));
  rec("fd_read.all.n",view().getUint32(nread,true));
  rec("fd_read.all.data",Buffer.from(u8().subarray(readAll,readAll+view().getUint32(nread,true))).toString());
  rec("fd_read.eof",imports.fd_read(0,readAllIov,1,nread));
  rec("fd_read.eof.n",view().getUint32(nread,true));

  rec("fd_sync",imports.fd_sync(0));
  rec("fd_datasync",imports.fd_datasync(0));
  rec("fd_filestat_set_size",imports.fd_filestat_set_size(0,BigInt(5)));
  rec("fd_filestat_get.after_size",imports.fd_filestat_get(0,filestat));
  rec("fd_filestat_get.after_size.size",view().getBigUint64(filestat+32,true));
  rec("fd_filestat_set_size.grow",imports.fd_filestat_set_size(0,BigInt(12)));
  rec("fd_filestat_get.after_grow",imports.fd_filestat_get(0,filestat));
  rec("fd_filestat_get.after_grow.size",view().getBigUint64(filestat+32,true));

  rec("fd_seek.stale",imports.fd_seek(0,BigInt(0),0,newoffset));
  rec("fd_write.after_size",imports.fd_write(0,seedIov,1,nwritten));
  rec("fd_write.after_size.n",view().getUint32(nwritten,true));

  rec("fd_close.bad",imports.fd_close(99));
  rec("fd_filestat_get.bad",imports.fd_filestat_get(99,filestat));
  rec("fd_seek.bad",imports.fd_seek(99,BigInt(0),0,newoffset));
  rec("fd_tell.bad",imports.fd_tell(99,newoffset));
  rec("fd_pread.bad",imports.fd_pread(99,preadIov,2,BigInt(0),nread));
  rec("fd_pwrite.bad",imports.fd_pwrite(99,pwriteIov,2,BigInt(0),nwritten));
  rec("fd_sync.bad",imports.fd_sync(99));
  rec("fd_datasync.bad",imports.fd_datasync(99));
  rec("fd_filestat_set_size.bad",imports.fd_filestat_set_size(99,BigInt(1)));

  rec("fd_pread.negative",imports.fd_pread(0,preadIov,2,BigInt(-1),nread));
  rec("fd_pwrite.negative",imports.fd_pwrite(0,pwriteIov,2,BigInt(-1),nwritten));
  rec("fd_seek.badwhence",imports.fd_seek(0,BigInt(0),9,newoffset));

  const beforeGrow=memory.buffer.byteLength;
  const grown=memory.grow(1);
  rec("memory.grow",grown);
  rec("memory.grow.before",beforeGrow);
  rec("memory.grow.after",memory.buffer.byteLength);
  rec("fd_tell.after_grow",imports.fd_tell(0,newoffset));
  rec("fd_tell.after_grow.value",view().getBigUint64(newoffset,true));
  rec("fd_filestat_get.after_grow2",imports.fd_filestat_get(0,filestat));
  rec("fd_filestat_get.after_grow2.size",view().getBigUint64(filestat+32,true));

  rec("seek.large",imports.fd_seek(0,4294967301n,0,newoffset));
  rec("seek.large.value",view().getBigUint64(newoffset,true));
  rec("seek.signed",imports.fd_seek(0,-4294967300n,1,newoffset));
  rec("seek.signed.value",view().getBigUint64(newoffset,true));
  rec("seek.negative",imports.fd_seek(0,-1n,0,newoffset));
  rec("seek.number",imports.fd_seek(0,1,0,newoffset));
  rec("seek.overflow",imports.fd_seek(0,3n,0,memory.buffer.byteLength-4));
  rec("tell.after-failed-seek",imports.fd_tell(0,newoffset));
  rec("tell.after-failed-seek.value",view().getBigUint64(newoffset,true));
  rec("stat.overflow",imports.fd_filestat_get(0,memory.buffer.byteLength-63));
  rec("pread.large",imports.fd_pread(0,preadIov,2,4294967297n,nread));
  rec("pread.large.n",view().getUint32(nread,true));
  const invalid=iov([[seedPtr,1],[memory.buffer.byteLength,1]]);
  rec("pwrite.invalid-vector",imports.fd_pwrite(0,invalid,2,1n,nwritten));
  rec("pwrite.after-invalid",fs.readFileSync("sample-"+version,"utf8"));
  rec("pread.invalid-vector",imports.fd_pread(0,invalid,2,1n,nread));
  fs.closeSync(fd);
  return out;
}
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(["preview1","unstable"].map(run))});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else{
  console.log("result="+answer);
}`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,2000));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  for(const rows of ref){
    const v=Object.fromEntries(rows);
    for(const name of ["fd_sync","fd_datasync","fd_filestat_get.0","fd_pread","fd_pwrite","fd_filestat_set_size","fd_tell.start","fd_seek.cur"])assert.equal(v[name],0,name);
    for(const name of ["type","dev","ino","nlink","size","atimeNs","mtimeNs","ctimeNs"])assert.equal(v["stat."+name],true,name);
    for(const name of ["alloc.zero","grow.alloc","alloc.shrink","advise.0","advise.1","advise.2","advise.3",
      "advise.4","advise.5","times.atime","times.mtime.now","renumber.self","renumber.unknown.self",
      "renumber.move","renumber.tell1","renumber.pread"])assert.equal(v[name],0,name);
    for(const name of ["times.conflict","times.conflict12","alloc.negative","advise.6"])assert.equal(v[name],28,name);
    for(const name of ["allocate.badfd","times.badfd","advise.badfd","renumber.badtarget","renumber.badsource","renumber.tell0"])assert.equal(v[name],8,name);
    assert.equal(v["renumber.replaced"],"EBADF");
    assert.equal(v["grow.size.value"],"16");
    assert.equal(v["renumber.tell1.value"],"3");
    assert.equal(v["renumber.pread.data"],"616263"+"00".repeat(13));
    assert.equal(v["renumber.pread.n"],16);
    assert.equal(v["times.atime.atime"],"3000000000");
    assert.equal(v["times.atime.mtime"],"200000000000");
    assert.equal(v["times.mtime.now.atime.preserved"],true);
    assert.equal(v["times.mtime.now.mtime.inrange"],true);
    assert.equal(v["fd_tell.after_pread.value"],"4");
    assert.equal(v["fd_tell.after_pwrite.value"],"4");
    assert.equal(v["fd_read.all.data"],"abXYZ123ij");
    assert.equal(v["seek.large.value"],"4294967301");
    assert.equal(v["seek.signed.value"],"1");
    assert.equal(v["tell.after-failed-seek.value"],"1");
    assert.equal(v["pread.large.n"],0);
    assert.equal(v["seek.overflow"],61);
    assert.equal(v["fd_seek.bad"],8);
    assert.equal(v["pwrite.invalid-vector"],61);
    assert.equal(v["pread.invalid-vector"],61);
    assert.equal(v["pwrite.after-invalid"],"abcdefghij\0\0");
  }
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.flat().length}));
}finally{rmSync(dir,{recursive:true,force:true})}
