// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {build} from "esbuild";
import config from "./build.cjs";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-fs-descriptors-"));
const app=join(dir,"app");
const probe=join(dir,"entry.cjs");

const handoff=String.raw`
  globalThis.__cavettoReceive=require("./standalone-entry.ts").onIdle;
  const pending=JSON.stringify({status:"OFFICIAL_BODY_DONE"});
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",pending],["insert",1,2,null]]));
`;
const script=String.raw`'use strict';
async function probeFiles(){
  const pairs=[];
  const fs=require("node:fs");
  function rejected(key,fn){
    try{fn();pairs.push([key,"no-throw"])}
    catch(error){pairs.push([key,error.code])}
  }
  const file='cavetto-bigint-stats.tmp';
  fs.writeFileSync(file,'abcdef');
  const st=fs.statSync(file,{bigint:true});
  pairs.push(['stat.bigint.isFile',st.isFile()===true]);
  pairs.push(['stat.bigint.size',st.size===6n]);
  pairs.push(['stat.bigint.mtimeMs',st.mtimeMs===st.mtimeNs/1000000n]);
  pairs.push(['stat.bigint.dates',st.mtime instanceof Date&&st.mtime.getTime()===Number(st.mtimeMs)]);
  const st2=fs.statSync(file,{bigint:true});
  const d1=st2.mtime,d2=st2.mtime;
  pairs.push(['stat.bigint.lazyDate',d1===d2]);st2.mtime=new Date(1);
  pairs.push(['stat.bigint.dateCache',st2.mtime.getTime()===1&&st2.mtimeMs===st.mtimeMs]);
  const h=await fs.promises.open(file,'r');
  const hst=await h.stat({bigint:true});
  await h.close();
  pairs.push(['handle.stat.bigint.isFile',hst.isFile()===true]);
  pairs.push(['handle.stat.bigint.size',hst.size===6n]);
  const statFd=fs.openSync(file,'r');
  const fst=fs.fstatSync(statFd,{bigint:true});
  fs.closeSync(statFd);
  pairs.push(['fstatSync.bigint.size',fst.size===6n]);
  const lst=await fs.promises.lstat(file,{bigint:true});
  pairs.push(['promises.lstat.bigint.size',lst.size===6n]);
  pairs.push(['noEntry.stat',fs.statSync(file+'-missing',{bigint:true,throwIfNoEntry:false})===undefined]);
  await fs.promises.lstat(file+'-missing',{bigint:true,throwIfNoEntry:false}).then(
    ()=>pairs.push(['noEntry.lstat','resolved']),e=>pairs.push(['noEntry.lstat',e.code]));
  pairs.push(['noEntry.stat.promise',await fs.promises.stat(file+'-missing',{throwIfNoEntry:false})===undefined]);
  fs.unlinkSync(file);
  const rel='probe-flush.txt';
  fs.writeFileSync(rel,'a',{flush:true});
  pairs.push(['writeFileSync-flush',fs.readFileSync(rel,'utf8')]);
  fs.appendFileSync(rel,'b',{flush:true});
  pairs.push(['appendFileSync-flush',fs.readFileSync(rel,'utf8')]);
  const fd=fs.openSync(rel,'a');
  await new Promise((res,rej)=>fs.writeFile(fd,'c',{flush:true},e=>e?rej(e):res()));
  await new Promise((res,rej)=>fs.close(fd,e=>e?rej(e):res()));
  pairs.push(['writeFile-fd-flush',fs.readFileSync(rel,'utf8')]);
  await fs.promises.appendFile(rel,'d',{flush:true});
  pairs.push(['promises-appendFile-flush',fs.readFileSync(rel,'utf8')]);
  try{fs.writeFileSync(rel,'e',{flush:'yes'});
  pairs.push(['invalid-flush',null])}catch(e){pairs.push(['invalid-flush',e.code])}
  pairs.push(['unchanged-writeFileSync',fs.readFileSync(rel,'utf8')]);
  const ac=new AbortController();ac.abort();
  try{await fs.promises.writeFile(rel,'z',{flush:true,signal:ac.signal});
  pairs.push(['preabort-writeFile',null])}catch(e){pairs.push(['preabort-writeFile',e.name])}
  pairs.push(['unchanged-after-failures',fs.readFileSync(rel,'utf8')]);
  fs.unlinkSync(rel);
  pairs.push(['removed',fs.existsSync(rel)]);

  const dest='tmp-views';
  const view=Buffer.from('xABCy').subarray(1,4);
  const options=Object.freeze({offset:1,length:2,position:0});
  const handle=await fs.promises.open(dest,'w+');
  try{
    const bad={offset:true};
    rejected('writeSync',()=>fs.writeSync(handle.fd,view,bad));
    rejected('write',()=>fs.write(handle.fd,view,bad,()=>{}));
    await handle.write(view,bad).then(()=>pairs.push(['write','ok']),e=>pairs.push(['handle.write',e.code]));
    let synchronous=true;
    const pending=new Promise((resolve,reject)=>fs.write(handle.fd,view,options,(e,n,b)=>{
      if(e)return reject(e);
      pairs.push(['slice',synchronous,n,b===view,fs.readFileSync(dest,'utf8')]);
      resolve();
    }));
    synchronous=false;
    await pending;
    const odd=await handle.write("abc",0,"hex").then(()=>"ok",e=>e.code);
    pairs.push(["oddHex",odd,(await handle.write("abcd",0,"hex")).bytesWritten]);
    pairs.push(["borrowedStat",await handle.stat.call({}).then(()=>"ok",e=>e.code)]);
  }finally{await handle.close()}
  rejected('exists',()=>fs.exists(dest,null));
  for(const key of ['mkdir','mkdtemp','unlink','rmdir'])rejected(key,()=>fs[key](123,()=>{}));
  let before=true;
  const check=new Promise(resolve=>fs.exists(dest,value=>{pairs.push(['exists',before,value]);resolve()}));
  before=false;
  await check;
  for(const method of ['createReadStream','createWriteStream']){
    for(const fd of ['0',-1,1.5,2147483648])rejected(method,()=>fs[method](null,{fd}));
    const history=[];
    const io={...fs,close(fd,cb){history.push(['close',fd]);cb(null)}};
    const stream=fs[method](null,{fd:0,fs:io});
    await new Promise((resolve,reject)=>{
      stream.once('error',reject);
      stream.once('close',()=>{history.push(['event']);resolve()});
      stream.destroy();
      stream.destroy();
    });
    pairs.push([method,history]);
  }
  // Both transitions must retain the prototype's predicates and precise fields.
  const watched='watched.txt';
  await new Promise((resolve,reject)=>{
    const watcher=fs.watchFile(watched,{bigint:true,interval:10},(curr,prev)=>{
      pairs.push(['watchFile',curr.isFile(),prev.isFile(),String(curr.size),typeof curr.mtimeNs]);
      if(curr.ino===0n)fs.writeFileSync(watched,'created');
      else{fs.unwatchFile(watched);resolve()}
    });
    watcher.on('error',reject);
  });
  const base='cavetto-rmdir-probe';
  fs.mkdirSync(base);
  const outcome=(fn)=>{try{fn();return 'no-throw'}catch(e){return e.code}};
  const tree=base+'/tree';
  fs.mkdirSync(tree+'/deep',{recursive:true});
  fs.writeFileSync(tree+'/deep/keep.txt','keep');
  fs.writeFileSync(base+'/sibling.txt','sib');
  fs.symlinkSync('tree',base+'/link');
  fs.rmdirSync(tree,{recursive:true});
  pairs.push(['recursive.files',fs.readFileSync(base+'/sibling.txt','utf8')]);
  pairs.push(['recursive.removed',fs.existsSync(tree)]);
  pairs.push(['recursive.symlink',outcome(()=>fs.rmdirSync(base+'/link',{recursive:true}))]);
  fs.mkdirSync(tree);
  fs.writeFileSync(tree+'/a.txt','a');
  pairs.push(['nonrecursive.nonempty',outcome(()=>fs.rmdirSync(tree))]);
  fs.unlinkSync(tree+'/a.txt');
  fs.rmdirSync(tree);
  pairs.push(['nonrecursive.empty',fs.existsSync(tree)]);
  fs.mkdirSync(tree+'/x',{recursive:true});
  fs.rmdirSync(tree,{recursive:true});
  pairs.push(['deleted',fs.existsSync(tree)]);
  pairs.push(['sibling.kept',fs.readFileSync(base+'/sibling.txt','utf8')]);
  pairs.push(['invalidOption.sync',outcome(()=>fs.rmdirSync(base+'/tree',{recursive:'yes'}))]);
  fs.mkdirSync(tree);
  let dispatched=false;
  const deletion=new Promise((resolve,reject)=>fs.rmdir(tree,{recursive:true},err=>{
    if(err)return reject(err);
    pairs.push(['rmdir.callback',dispatched,fs.existsSync(tree)]);
    resolve();
  }));
  dispatched=true;
  await deletion;
  const sibling=base+'/sibling.txt';
  for(const ignore of ['',5,{},[],['ok',7],['',1]]){
    const result=outcome(()=>fs.watch(sibling,{ignore}).close());
    pairs.push(['watch.ignore',ignore,result]);
  }
  const order=[];
  const reader=fs.createReadStream(sibling,{fs:{...fs,open(p,flags,mode,cb){
    order.push('open');
    process.nextTick(()=>cb(Object.assign(new Error('boom'),{code:'EIO'})));
  }}});
  await new Promise(resolve=>{
    reader.on('error',e=>order.push(['error',e.code,reader.destroyed]));
    reader.once('close',()=>{order.push('close');resolve()});
  });
  pairs.push(['readStream.order',order]);
  fs.rmSync(base,{recursive:true,force:true});
  {
    const path=require('node:path');
    const {pathToFileURL}=require('node:url');
    const {join}=path;

    const dir=fs.mkdtempSync(join('.','cavetto-probe-'));

    const rel=join(dir,'probe space file.txt');
    fs.writeFileSync(rel,'alpha');
    const validURL=pathToFileURL(path.resolve(rel));
    const readSync=(key,p)=>{try{return [key,'ok',fs.readFileSync(p,'utf8')]}catch(e){return [key,'err',e.code,e.name]}};
    const readAsync=(key,p)=>new Promise(resolve=>{try{fs.readFile(p,'utf8',(e,d)=>e?resolve([key,'err',e.code,e.name]):resolve([key,'ok',d]))}catch(e){resolve([key,'throw',e.code,e.name])}});
    const cases=[
      ['valid',validURL],
      ['hostname',new URL('file://example.com' + validURL.pathname)],
      ['slash',new URL('file:///test%2Ffile')],
      ['nul',new URL('file://' + validURL.pathname + '%00')],
      ['scheme',new URL('http://localhost' + validURL.pathname)],
    ];
    for(const [key,url] of cases){
      pairs.push(readSync('sync:'+key,url));
      pairs.push(await readAsync('async:'+key,url));
    }
    const nulPath=rel+'\0tail';
    pairs.push(readSync('sync:nulpath',nulPath));
    pairs.push(await readAsync('async:nulpath',nulPath));
    fs.rmSync(dir,{recursive:true,force:true});
  }
  {
    const target='open-mode.tmp';
    for(const mode of [0o100600,'100600']){
      const fd=fs.openSync(target,'w',mode);
      try{pairs.push(['openSync',fs.fstatSync(fd).mode&0o777])}
      finally{fs.closeSync(fd)}
      fs.unlinkSync(target);
      const handle=await fs.promises.open(target,'w',mode);
      try{pairs.push(['open', (await handle.stat()).mode&0o777])}
      finally{await handle.close()}
      fs.unlinkSync(target);
    }
    try{fs.openSync(target,'w',false);pairs.push(['mode','accepted'])}
    catch(e){pairs.push(['mode',e.code])}
  }
  {
    const record=(key,value)=>pairs.push([key,value]);
    const probe='custom-bigint-stats.tmp';
    fs.writeFileSync(probe,'abcdef');
    const stats=fs.statSync(probe,{bigint:true});
    const awaited=await fs.promises.stat(probe,{bigint:true});
    record('statSync.isFile',stats.isFile());
    record('statSync.size',stats.size.toString());
    record('statSync.isBigInt',typeof stats.size==='bigint'&&typeof stats.mtimeNs==='bigint');
    record('statSync.instance',stats instanceof fs.Stats);
    record('statSync.number',fs.statSync(probe).constructor.name);
    record('statSync.name',stats.constructor.name);
    record('statSync.nsRelation',stats.mtimeMs===stats.mtimeNs/1000000n);
    record('promises.stat.isFile',awaited.isFile());
    record('promises.stat.size',awaited.size.toString());
    record('promises.stat.isBigInt',typeof awaited.size==='bigint');
    record('promises.stat.name',awaited.constructor.name);
    record('promises.stat.nsRelation',awaited.mtimeMs===awaited.mtimeNs/1000000n);
  }
  {
    function settle(promise){
      return promise.then(value=>({ok:true,value}),error=>({ok:false,name:error.name,code:error.code}));
    }
    const target="watch-file.tmp";
    fs.writeFileSync(target,'x');
    const invalid=[1, {encoding:7}, {persistent:1}, {recursive:"yes"}, {signal:1},
      {maxQueue:"silly"},{maxQueue:1.5},{overflow:"drop"}];
    for(const opts of invalid){
      const iterator=fs.promises.watch(target,opts);
      pairs.push(['invalid',opts,await settle(iterator.next())]);
    }
    for(const early of [true,false]){
      const controller=new AbortController();
      const reason=new Error('cancel');
      if(early)controller.abort(reason);
      const watcher=fs.promises.watch(target,{signal:controller.signal});
      const next=watcher.next();
      if(!early)controller.abort(reason);
      try{await next; pairs.push(['abort','unexpected'])}
      catch(e){pairs.push(['abort',early,e.name,e.code,e.cause===reason])}
      pairs.push(['complete',(await watcher.next()).done]);
    }
  }
  {
    const missing="no-such-file";
    const record = (label, err) => {
      const expected=label.includes('"recursive":true')?require("node:path").resolve(missing):missing;
      pairs.push({
        label,
        isError: err instanceof Error,
        name: err && err.name,
        code: err && err.code,
        syscall: err && err.syscall,
        errno: err && err.errno,
        path: err && err.path===expected,
        filename: err && err.filename===expected,
        hasMessage: typeof (err && err.message) === "string",
        messageEndsWithPath:
          typeof (err && err.message) === "string" &&
          err.message.includes(missing)
      });
    };

    const watchOptions = (opts) => {
      let watcher;
      try {
        watcher = fs.watch(missing, opts, () => {});
      } catch (err) {
        record(JSON.stringify(opts), err);
        return;
      }
      pairs.push({
        label: JSON.stringify(opts),
        isError: false,
        closedTwice: (() => {
          let threw = false;
          try {
            watcher.close();
            watcher.close();
          } catch (_) {
            threw = true;
          }
          return !threw;
        })()
      });
    };

    let thrown = null;
    try {
      fs.watch(missing, () => {});
    } catch (err) {
      thrown = err;
    }
    record("default", thrown);

    watchOptions({ throwIfNoEntry: true });
    watchOptions({ throwIfNoEntry: false });
    watchOptions({ recursive: true, throwIfNoEntry: true });
    watchOptions({ recursive: true, throwIfNoEntry: false });
    watchOptions({ recursive: false, throwIfNoEntry: true });
    watchOptions({ recursive: false, throwIfNoEntry: false });
  }
  {
    function callbackResult(pathname, options) {
      return new Promise((resolve) => {
        const order = [];
        try {
          fs.mkdir(pathname, options, (err, result) => {
            order.push('callback');
            resolve({
              error: err ? (err.code || err.name) : null,
              syscall: err && err.syscall,
              result: result === undefined ? 'undefined' : result,
              order
            });
          });
          order.push('returned');
        } catch (err) {
          order.push('threw');
          resolve({ error: err.code || err.name, order });
        }
      });
    }

    function promiseResult(pathname, options) {
      return fs.promises.mkdir(pathname, options).then(
        (result) => ({ error: null, result: result === undefined ? 'undefined' : result }),
        (err) => ({ error: err.code || err.name, syscall: err.syscall })
      );
    }

    let serial=0;
    for(const options of [{recursive:1},{recursive:null},{mode:false},{mode:'999'},{mode:-1},{mode:null},'700',true]){
      const name=()=> 'options-dir-'+(++serial);
      try{fs.mkdirSync(name(),options);pairs.push(['sync','ok'])}
      catch(e){pairs.push(['sync',e.code])}
      pairs.push(['callback',await callbackResult(name(),options)]);
      pairs.push(['promise',await promiseResult(name(),options)]);
    }
  }
  return pairs;
  }
function emit(pairs){
  const result=JSON.stringify({status:"PASS",payload:JSON.stringify(pairs)});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["text",2,result]]));
  else console.log("result="+result);
}
probeFiles().then(emit,err=>emit({error:String(err)}));`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}

try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  await build({...config.base,outfile:probe,plugins:[config.app],stdin:{resolveDir:import.meta.dirname,contents:handoff+script}});
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,app],dir);
  assert.ok(Array.isArray(ref)&&ref.length===134,JSON.stringify(ref));
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
