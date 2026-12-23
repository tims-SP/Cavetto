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
  {
    const {once} = require("node:events");
    const dir = "watch-signal";
    fs.mkdirSync(dir);
    const count = () => process.getActiveResourcesInfo().filter(type => type === "FSEventWrap").length;
    const baseline = count();
    const failures = [];
    const invalid = [1, false, null, {}];
    // One failed registration per available watcher slot.
    for (let i = 0; i < 16; i++) {
      try { fs.watch(dir, {signal: invalid[i % invalid.length]}).close(); }
      catch (error) { failures.push([error.name, error.code, error.message, count() - baseline]); }
    }
    pairs.push(["watch.invalidSignal", failures]);
    const watcher = fs.watch(dir, {signal: new AbortController().signal});
    const active = count() - baseline;
    const changed = once(watcher, "change");
    fs.writeFileSync(dir + "/fresh", "ok");
    const notification = await changed;
    const closed = once(watcher, "close");
    watcher.close();
    await closed;
    // The close event precedes disposal of the underlying handle.
    await new Promise(resolve => setImmediate(() => setImmediate(resolve)));
    pairs.push(["watch.afterInvalidSignal", active, notification, count() - baseline]);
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
  {
    const base = "probe-copy";
    fs.mkdirSync(base);
    const src = base + "/src.txt", dst = base + "/dst.txt", missing = base + "/missing.txt";
    fs.writeFileSync(src, "payload");
    const originalMode = fs.statSync(src).mode & 0o777;
    fs.copyFileSync(src, dst);
    pairs.push(["sync-created-mode", (fs.statSync(dst).mode & 0o777) === originalMode]);
    await fs.promises.copyFile(src, dst);
    pairs.push(["async-overwrite-mode", (fs.statSync(dst).mode & 0o777) === originalMode]);
    fs.chmodSync(src, 384);
    const err = (e) => ({ name: e.name, code: e.code, message: e.message, path: e.path, dest: e.dest, errno: e.errno });
    pairs.push(["sync-ok", fs.copyFileSync(src, dst), fs.readFileSync(dst, "utf8"), (fs.statSync(src).mode & 511) === (fs.statSync(dst).mode & 511)]);
    let ee;
    try {
      fs.copyFileSync(src, dst, 1);
    } catch (e) {
      ee = err(e);
    }
    pairs.push(["sync-eexist", ee]);
    let ms;
    try {
      fs.copyFileSync(missing, dst);
    } catch (e) {
      ms = err(e);
    }
    pairs.push(["sync-missing", ms]);
    for (const bad of ["bogus", null, void 0, 2, -1, {}]) {
      let r;
      try {
        r = fs.copyFileSync(src, dst, bad);
      } catch (e) {
        r = err(e);
      }
      pairs.push(["sync-flag", JSON.stringify(bad), r]);
    }
    await new Promise((res, rej) => fs.copyFile(src, base + "/cb1.txt", (e) => {
      if (e) return rej(e);
      pairs.push(["cb-ok", fs.readFileSync(base + "/cb1.txt", "utf8")]);
      res();
    }));
    await new Promise((res) => fs.copyFile(src, base + "/cb1.txt", 1, (e) => {
      pairs.push(["cb-eexist", err(e)]);
      res();
    }));
    await new Promise((res) => fs.copyFile(missing, base + "/cb2.txt", (e) => {
      pairs.push(["cb-missing", err(e)]);
      res();
    }));
    let typeErr;
    try {
      fs.copyFile(src, base + "/t2.txt", "bogus", () => {
      });
    } catch (e) {
      typeErr = err(e);
    }
    pairs.push(["cb-flag-sync", typeErr]);
    const order = [];
    await new Promise((res) => {
      fs.copyFile(src, base + "/order.txt", (e) => {
        order.push("callback");
        pairs.push(["cb-order", order.slice()]);
        res();
      });
      order.push("return");
    });
    pairs.push(["prom-ok", await fs.promises.copyFile(src, base + "/p1.txt").then(() => fs.readFileSync(base + "/p1.txt", "utf8"))]);
    pairs.push(["prom-eexist", err(await fs.promises.copyFile(src, base + "/p1.txt", 1).catch((e) => e))]);
    pairs.push(["prom-missing", err(await fs.promises.copyFile(missing, base + "/p2.txt").catch((e) => e))]);
    pairs.push(["prom-flag", err(await fs.promises.copyFile(src, base + "/p3.txt", "bogus").catch((e) => e))]);
    fs.chmodSync(src, 0o700);
    fs.copyFileSync(src, dst);
    pairs.push(["sync-mode", fs.statSync(dst).mode & 0o777]);
    fs.chmodSync(src, 0o600);
    await fs.promises.copyFile(src, dst);
    pairs.push(["promise-mode", fs.statSync(dst).mode & 0o777]);
    fs.rmSync(base, { recursive: true, force: true });
  }
  {
    const root = fs.mkdtempSync("cavetto-probe-");
    const parentString = root, parentBuffer = Buffer.from(root);
    const file = "alpha.txt", dir = "beta";
    fs.writeFileSync(parentString + "/" + file, "x");
    fs.mkdirSync(parentString + "/" + dir);
    const norm = (v) => v.name.toString();
    const byName = (a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0;
    const types = (list) => list.map((v) => ({ name: norm(v), buffer: Buffer.isBuffer(v.name), file: v.isFile(), dir: v.isDirectory() })).sort(byName);
    const encOptions = [{ withFileTypes: true, encoding: "buffer" }, { withFileTypes: true, encoding: "utf8" }];
    for (const enc of encOptions) {
      const out = fs.readdirSync(parentString, enc);
      pairs.push(["sync-string", enc.encoding, types(out)]);
      const outB = fs.readdirSync(parentBuffer, enc);
      pairs.push(["sync-buffer", enc.encoding, types(outB)]);
      const cbResult = await new Promise((res, rej) => fs.readdir(parentString, enc, (e, v) => e ? rej(e) : res(v)));
      pairs.push(["callback-string", enc.encoding, types(cbResult)]);
      const cbB = await new Promise((res, rej) => fs.readdir(parentBuffer, enc, (e, v) => e ? rej(e) : res(v)));
      pairs.push(["callback-buffer", enc.encoding, types(cbB)]);
      const pr = await fs.promises.readdir(parentString, enc);
      pairs.push(["promise-string", enc.encoding, types(pr)]);
      const prB = await fs.promises.readdir(parentBuffer, enc);
      pairs.push(["promise-buffer", enc.encoding, types(prB)]);
      const filesOnly = fs.readdirSync(parentString, { withFileTypes: true, encoding: enc.encoding }).filter((d) => d.isFile()).map(norm);
      pairs.push(["files-only", enc.encoding, filesOnly]);
      const dirsOnly = fs.readdirSync(parentString, { withFileTypes: true, encoding: enc.encoding }).filter((d) => d.isDirectory()).map(norm);
      pairs.push(["dirs-only", enc.encoding, dirsOnly]);
    }
    fs.rmSync(root, { recursive: true, force: true });
  }
  {
    const base = fs.mkdtempSync("fs-probe-");
    const path = base + "/f";
    const errFields = (e) => ({ name: e.name, message: e.message, code: e.code, errno: e.errno ?? null, syscall: e.syscall ?? null });
    const push = (n, v) => pairs.push([n, JSON.stringify(v)]);
    const fd = fs.openSync(path, "w+");
    try {
      fs.writeSync(fd, Buffer.from("abcdef"));
      const view = Uint8Array.from([88, 89, 90, 87]).subarray(1, 3);
      const w = fs.writeSync(fd, view, 0, 2, 1);
      push("writeSync-valid-view", { w });
      const bad = [["neg-offset", () => fs.writeSync(fd, view, -1, 1, 0)], ["over-offset", () => fs.writeSync(fd, view, 3, 1, 0)], ["neg-length", () => fs.writeSync(fd, view, 0, -1, 0)], ["over-length", () => fs.writeSync(fd, view, 0, 4, 0)]];
      for (const [n, fn] of bad) {
        try {
          fn();
          push(n, { threw: false });
        } catch (e) {
          push(n, { threw: true, fields: errFields(e) });
        }
      }
      const buf = Buffer.alloc(3);
      const r = fs.readSync(fd, buf, 0, 3, 0);
      push("readSync-valid-boundary", { r, text: buf.toString("latin1") });
      for (const [n, a] of [["read-neg-offset", [fd, buf, -1, 1, 0]], ["read-over-length", [fd, buf, 0, 9, 0]], ["read-neg-position", [fd, buf, 0, 1, -5]]]) {
        try {
          fs.readSync(...a);
          push(n, { threw: false });
        } catch (e) {
          push(n, { threw: true, fields: errFields(e) });
        }
      }
      const run2 = (name, call) => new Promise((res) => {
        let sync = true;
        try {
          call((e, n) => {
            push(name, { sync, err: e ? errFields(e) : null, n });
            res();
          });
        } catch (e) {
          push(name, { threw: true, sync, fields: errFields(e) });
          res();
        }
        sync = false;
      });
      await run2("write-async-invalid", (cb) => fs.write(fd, view, -1, 1, 0, cb));
      await run2("write-async-valid", (cb) => fs.write(fd, Buffer.from("Q"), 0, 1, 5, cb));
      await run2("read-async-invalid", (cb) => fs.read(fd, buf, 0, 99, 0, cb));
      const rb = Buffer.alloc(6);
      await run2("read-async-valid", (cb) => fs.read(fd, rb, 0, 6, 0, cb));
      push("final-bytes", { text: rb.toString("latin1") });
    } finally {
      try {
        fs.closeSync(fd);
      } catch {
      }
    }
    try {
      fs.rmSync(base, { recursive: true, force: true });
    } catch {
    }
  }
  {
    const bad = 1073741823;
    const ops = [
      ["read", ["sync", "callback"], (s, cb) => s ? fs.readSync(bad, Buffer.alloc(1), 0, 1, 0) : fs.read(bad, Buffer.alloc(1), 0, 1, 0, cb)],
      ["write", ["sync", "callback"], (s, cb) => s ? fs.writeSync(bad, Buffer.from("x"), 0, 1, 0) : fs.write(bad, Buffer.from("x"), 0, 1, 0, cb)],
      ["fstat", ["sync", "callback"], (s, cb) => s ? fs.fstatSync(bad) : fs.fstat(bad, cb)],
      ["ftruncate", ["sync", "callback"], (s, cb) => s ? fs.ftruncateSync(bad, 0) : fs.ftruncate(bad, 0, cb)],
      ["fchmod", ["sync", "callback"], (s, cb) => s ? fs.fchmodSync(bad, 420) : fs.fchmod(bad, 420, cb)],
      ["futimes", ["sync", "callback"], (s, cb) => s ? fs.futimesSync(bad, 0, 0) : fs.futimes(bad, 0, 0, cb)],
      ["fdatasync", ["sync", "callback"], (s, cb) => s ? fs.fdatasyncSync(bad) : fs.fdatasync(bad, cb)],
      ["fsync", ["sync", "callback"], (s, cb) => s ? fs.fsyncSync(bad) : fs.fsync(bad, cb)],
      ["close", ["sync", "callback"], (s, cb) => s ? fs.closeSync(bad) : fs.close(bad, cb)]
    ];
    for (const [op, versions, fn] of ops) {
      for (const version of versions) {
        const record = (e, timing) => pairs.push([op, version, timing, e?.name, e?.code, e?.errno, e?.message, e?.syscall]);
        if (version === "sync") {
          try {
            fn(true, null);
            record(null, "return");
          } catch (error) {
            record(error, "throw");
          }
        } else {
          await new Promise((resolve) => {
            let sync = true;
            try {
              fn(false, (e) => {
                record(e, sync ? "sync" : "async");
                resolve();
              });
            } catch (error) {
              record(error, "throw");
              resolve();
            }
            sync = false;
          });
        }
      }
    }
  }
  {
    const root = "path-errors";
    fs.mkdirSync(root);
    const rel = (p) => root + "/" + p;
    const snap = (e) => ({ path: e.path, dest: e.dest, syscall: e.syscall, errno: e.errno, message: e.message });
    const probe = (fn) => {
      try {
        fn();
        return { ok: true };
      } catch (e) {
        return { ok: false, error: snap(e) };
      }
    };
    const keep = rel("keep.txt");
    fs.writeFileSync(keep, "x");
    try {
      fs.mkdirSync(rel("d1"));
      pairs.push(["link existing dest", probe(() => fs.linkSync(keep, rel("d1")))]);
      pairs.push(["link missing source", probe(() => fs.linkSync(rel("missing"), rel("out")))]);
      fs.mkdirSync(rel("d2"));
      pairs.push(["rename existing dest", probe(() => fs.renameSync(keep, rel("d2")))]);
      const missing = rel("nofile");
      pairs.push(["rename missing source", probe(() => fs.renameSync(missing, rel("renamed")))]);
      pairs.push(["symlink existing dest", probe(() => fs.symlinkSync("a", rel("d1")))]);
      pairs.push(["mkdir existing dest", probe(() => fs.mkdirSync(rel("d1")))]);
      pairs.push(["readlink", probe(() => fs.readlinkSync(keep))]);
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  }
  {
    const path = require("node:path");
    const base = "lookup-prefix";
    fs.mkdirSync(base);
    const missing = path.join(base, "nested", "missing", "target");
    const norm = (e) => e && typeof e === "object" ? { code: e.code, syscall: e.syscall, errno: e.errno, path: e.path ? path.relative(process.cwd(), e.path) : void 0 } : e;
    const snap = (e) => {
      const n = norm(e);
      return n && typeof n === "object" ? { code: n.code, syscall: n.syscall, errno: n.errno, path: n.path } : String(n);
    };
    const cases = ["realpathSync", "realpathSync.native", "realpath", "realpath.native"];
    for (const key of cases) {
      const fn = key.endsWith(".native") ? fs[key.split(".")[0]].native : fs[key];
      if (typeof fn !== "function") {
        pairs.push(["missing", key, "unavailable"]);
        continue;
      }
      let out;
      if (key === "realpathSync" || key === "realpathSync.native") {
        try {
          out = fn(missing);
        } catch (e) {
          out = snap(e);
        }
      } else {
        out = await new Promise((resolve) => {
          let called = false, sync = true;
          const cb = (err, res) => {
            if (called) return;
            called = true;
            resolve([sync, err ? snap(err) : res]);
          };
          try {
            fn(missing, cb);
            sync = false;
          } catch (e) {
            resolve(snap(e));
          }
        });
      }
      pairs.push(["missing", key, out]);
    }
    for (const key of ["realpath"]) {
      const fn = fs.promises[key];
      if (typeof fn !== "function") {
        pairs.push(["missing", "promises." + key, "unavailable"]);
        continue;
      }
      try {
        pairs.push(["missing", "promises." + key, ["ok", path.relative(process.cwd(), await fn(missing))]]);
      } catch (e) {
        pairs.push(["missing", "promises." + key, snap(e)]);
      }
    }
    try {
      fs.rmSync(base, { recursive: true, force: true });
    } catch {
    }
  }
  {
    const path = require("node:path");
    const base = "timestamp-links";
    fs.mkdirSync(base);
    const target = path.join(base, "target.txt");
    fs.writeFileSync(target, "data");
    const link = path.join(base, "link");
    fs.symlinkSync("target.txt", link);
    const before = fs.statSync(target).mtimeMs;
    const parentTime = fs.statSync(base).mtimeMs;
    await new Promise((resolve, reject) => fs.lutimes(link, new Date(1_000_000), new Date(1_000_000), (err) => err ? reject(err) : resolve()));
    pairs.push(["symlink-mtime", fs.lstatSync(link).mtimeMs, fs.lstatSync(link).isSymbolicLink()]);
    pairs.push(["target-unchanged", fs.statSync(target).mtimeMs === before]);
    pairs.push(["parent-unchanged", fs.statSync(base).mtimeMs === parentTime]);
    const dangling = path.join(base, "dangling");
    fs.symlinkSync("missing.txt", dangling);
    await new Promise((resolve, reject) => fs.lutimes(dangling, 12.5, 12.5, (err) => err ? reject(err) : resolve()));
    pairs.push(["dangling-mtime", fs.lstatSync(dangling).mtimeMs]);
    const frac = path.join(base, "frac");
    fs.symlinkSync("target.txt", frac);
    await new Promise((resolve, reject) => fs.lutimes(frac, 123456.789, 123456.789, (err) => err ? reject(err) : resolve()));
    pairs.push(["fractional", String(Math.round(fs.lstatSync(frac).mtimeMs))]);
    const pre = path.join(base, "pre");
    fs.symlinkSync("target.txt", pre);
    await new Promise((resolve, reject) => fs.lutimes(pre, new Date(-86500500), new Date(-86500500), (err) => err ? reject(err) : resolve()));
    pairs.push(["preepoch", String(Math.round(fs.lstatSync(pre).mtimeMs))]);
    await new Promise((resolve) => fs.lutimes(path.join(base, "missing-link"), 1, 1, (err) => {
      pairs.push(["enoent", err && err.code]);
      resolve();
    }));
    await new Promise((resolve) => fs.lutimes(target, 1, 1, (err) => {
      pairs.push(["regular", err && err.code]);
      resolve();
    }));
    fs.lutimesSync(link, 10, 20);
    pairs.push(["sync", fs.lstatSync(link).mtimeMs]);
    await fs.promises.lutimes(link, 30, 40);
    pairs.push(["promise", fs.lstatSync(link).mtimeMs, fs.statSync(target).mtimeMs]);
    fs.rmSync(base, {recursive:true});
  }
  {
    const path = require("node:path");
    const d="cp-deref";
    fs.rmSync(d,{recursive:true,force:true});
    fs.mkdirSync(d);
    const src=path.join(d,"a"), target=path.join(d,"target"), b=path.join(d,"b");
    const c=path.join(d,"c"), c2=path.join(d,"c2"), e=path.join(d,"e"), x=path.join(d,"x");
    fs.writeFileSync(src,"file a");
    fs.writeFileSync(target,"target");
    fs.mkdirSync(b);
    fs.symlinkSync("b",c,"dir");
    fs.symlinkSync("b",c2,"dir");
    fs.symlinkSync("target",e,"file");
    fs.symlinkSync("missing",x);
    let calledInline=true;
    const copying=new Promise((resolve,reject)=>fs.cp(src,c,{dereference:false},err=>{
      if(err)return reject(err);
      pairs.push(["async-dir-symlink",calledInline,fs.lstatSync(c).isFile(),fs.readFileSync(c,"utf8")]);
      resolve();
    }));
    calledInline=false;
    await copying;
    pairs.push(["async-referent-preserved",fs.lstatSync(e).isSymbolicLink(),fs.readFileSync(e,"utf8"),fs.readFileSync(target,"utf8")]);
    fs.cpSync(src,c2,{dereference:false});
    pairs.push(["sync-dir-symlink",fs.lstatSync(c2).isFile(),fs.readFileSync(c2,"utf8")]);
    fs.cpSync(src,e,{dereference:false});
    pairs.push(["sync-file-symlink-unlinked",fs.lstatSync(e).isFile(),fs.readFileSync(e,"utf8"),fs.readFileSync(target,"utf8")]);
    fs.symlinkSync("missing",path.join(d,"x2"));
    let code1=null; try{fs.cpSync(src,path.join(d,"x2"),{dereference:false});}catch(err){code1=err.code;}
    pairs.push(["sync-dangling-copied",code1??null,fs.lstatSync(path.join(d,"x2")).isFile()]);
    fs.symlinkSync("missing",path.join(d,"x3"));
    let code2=null; await new Promise(r=>fs.cp(src,path.join(d,"x3"),{dereference:false,force:false,errorOnExist:true},err=>{code2=err?.code??null;r();}));
    pairs.push(["async-dangling-force-false",code2,fs.lstatSync(path.join(d,"x3")).isSymbolicLink()]);
    await fs.promises.cp(src,x,{force:false});
    pairs.push(["preserved",fs.lstatSync(x).isSymbolicLink()]);
    fs.cpSync(src,x,{filter:()=>false});
    pairs.push(["filtered",fs.lstatSync(x).isSymbolicLink()]);
    await fs.promises.cp(src,x);
    pairs.push(["replaced",fs.lstatSync(x).isFile(),fs.readFileSync(x,"utf8"),fs.statSync(b).isDirectory()]);
    fs.rmSync(d,{recursive:true});
  }
  {
    const promises=fs.promises,base="cp-test";
    for (const variant of ['sync','promise']) {
      const call = async (src,dest,opt) => {
       try { if (variant === 'sync') fs.cpSync(src,dest,opt); else await promises.cp(src,dest,opt); return 'ok'; }
       catch (e) { return e.code || e.name || 'error'; }
      };
      const dir='cp-'+variant;
      let root = base+'/'+dir;
      await promises.mkdir(root,{recursive:true});
      await promises.writeFile(root+'/target-file','source-data');
      await promises.symlink('target-file', root+'/link');
      const before = await promises.readlink(root+'/link');
      const r1 = await call(root+'/target-file', root+'/link');
      const after1 = await promises.readlink(root+'/link').catch(()=>null);
      pairs.push(['cp '+variant+' symlink target', r1, before, after1]);
      await promises.writeFile(root+'/rej-src','a');
      await promises.symlink('target-file', root+'/rej-link');
      const r2 = await call(root+'/rej-src', root+'/rej-link', {filter: ()=>false});
      const after2 = await promises.readlink(root+'/rej-link').catch(()=>null);
      pairs.push(['cp '+variant+' filter false', r2, after2]);
      await promises.writeFile(root+'/throw-src','a');
      await promises.symlink('target-file', root+'/throw-link');
      const r3 = await call(root+'/throw-src', root+'/throw-link', {filter: ()=>{ throw new Error('filter-boom'); }});
      const after3 = await promises.readlink(root+'/throw-link').catch(()=>null);
      pairs.push(['cp '+variant+' filter throws', r3, after3]);
      await promises.writeFile(root+'/exist-src','a');
      await promises.writeFile(root+'/exist-dest','b');
      const before4 = await promises.readFile(root+'/exist-dest','utf8');
      const r4 = await call(root+'/exist-src', root+'/exist-dest', {force:false, errorOnExist:true});
      const after4 = await promises.readFile(root+'/exist-dest','utf8');
      pairs.push(['cp '+variant+' errorOnExist', r4, before4, after4]);
      await promises.writeFile(root+'/badmode-src','a');
      await promises.symlink('target-file', root+'/badmode-link');
      const r5 = await call(root+'/badmode-src', root+'/badmode-link', {force:'invalid'});
      const after5 = await promises.readlink(root+'/badmode-link').catch(()=>null);
      const r5b = await call(root+'/badmode-src', root+'/badmode-link', {mode:'invalid'});
      const after5b = await promises.readlink(root+'/badmode-link').catch(()=>null);
      pairs.push(['cp '+variant+' invalid options before unlink', r5, after5, r5b, after5b]);
      await promises.symlink('target-file', root+'/missing-link');
      const r6 = await call(root+'/missing-src', root+'/missing-link');
      const after6 = await promises.readlink(root+'/missing-link').catch(()=>null);
      pairs.push(['cp '+variant+' missing source', r6, after6]);
    }
    const src=base+'/source', link=base+'/link';
    fs.writeFileSync(src,"payload");
    fs.symlinkSync("source",link);
    for(const options of [null,[],{force:undefined},{mode:8},{mode:1.5},{filter:null},
                           {recursive:"yes"},{dereference:true,verbatimSymlinks:true}]){
      const snapshot=e=>[e.name,e.code,e.message,fs.readlinkSync(link)];
      try { fs.cp(src,link,options,()=>{throw Error("unexpected callback")}); }
      catch(e){ pairs.push(["callback-threw",snapshot(e)]); }
      let inline=true;
      const copying=promises.cp(src,link,options).catch(e=>pairs.push(["rejection",inline,snapshot(e)]));
      inline=false;
      await copying;
    }
    await promises.rm(base,{recursive:true});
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
  assert.ok(Array.isArray(ref)&&ref.length===265,JSON.stringify(ref));
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:ref.length}));
}finally{rmSync(dir,{recursive:true,force:true})}
