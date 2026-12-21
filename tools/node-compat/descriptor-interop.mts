// Spec: docs/specs/node-compat.md
// Check descriptor reuse, read timing and positional I/O in isolated files.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const exe=process.argv[2];
if(!exe||process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-fd-"));
const probe=join(dir,"descriptor.cjs");
const script=String.raw`{
  const fs=process.getBuiltinModule("fs");
  const report=payload=>{
    const line=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
    if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
    else console.log("result="+line);
  };
  async function checkLifetime(fs) {
    const trace = [];
    const err = e => ({name: e.name, code: e.code, syscall: e.syscall, message: e.message});
    fs.writeFileSync('handle.txt', 'first');
    const first = await fs.promises.open('handle.txt', 'r+');
    let closeEvents = 0;
    first.on('close', () => { closeEvents++; });
    await Promise.all([first.close(), first.close()]);
    const second = await fs.promises.open('handle.txt', 'r');
    const methods = [
      ['stat', () => first.stat()],
      ['read', () => first.read(Buffer.alloc(4), 0, 4, 0)],
      ['write', () => first.write('x', 0)],
      ['readv', () => first.readv([Buffer.alloc(2)], 0)],
      ['writev', () => first.writev([Buffer.from('x')], 0)],
      ['chmod', () => first.chmod(0o644)],
      ['chown', () => first.chown(0, 0)],
      ['utimes', () => first.utimes(new Date(), new Date())],
      ['truncate', () => first.truncate(0)],
      ['sync', () => first.sync()],
      ['datasync', () => first.datasync()],
      ['readFile', () => first.readFile()],
      ['writeFile', () => first.writeFile('y')]
    ];
    for (const [name, run] of methods) {
      try {
        await run();
        trace.push({method: name, rejected: false});
      } catch (e) {
        trace.push({method: name, rejected: true, error: err(e)});
      }
    }
    trace.push({closeEvents, fd: first.fd});
    const contents = await second.readFile('utf8');
    await second[Symbol.asyncDispose]();
    await second[Symbol.asyncDispose]();
    trace.push({contents, secondFd: second.fd});
    return trace;
  }
  async function checkReads(fs){
    const trace=[];
    const rec=(name,fn)=>{
      try { trace.push({name,actual:fn()}); }
      catch(e) { trace.push({name,error:{code:e.code,message:e.message}}); }
    };
    fs.writeFileSync('view.txt','hello world');
    const fd=fs.openSync('view.txt','r');
    const view=new Uint8Array(0);
    rec('zeroEmptyBuf',()=>fs.readSync(fd,view,0,0,0));
    rec('nonzeroEmptyBuf',()=>fs.readSync(fd,view,0,5,0));

    rec('emptyCallback',()=>fs.read(fd,view,0,5,0,()=>{throw Error('unexpected callback')}));
    let inline=true;
    const pending=new Promise((resolve,reject)=>{
      fs.read(fd,null,(err,bytesRead,buffer)=>{
        if(err) reject(err);
        else resolve({bytesRead,size:buffer.length,inline});
      });
    });
    inline=false;
    const callback=await pending;
    fs.closeSync(fd);
    rec('encodingSync',()=>fs.readFileSync('missing','bogus'));
    rec('encodingCallback',()=>fs.readFile('missing','bogus',()=>{throw Error('unexpected callback')}));
    rec('encodingDirectory',()=>fs.opendirSync('missing',{encoding:'bogus'}));
    try { await fs.promises.readFile('missing','bogus'); }
    catch(e) { trace.push({name:'encodingPromise',error:{code:e.code,message:e.message}}); }
    return {trace,callback};
  }
  async function checkPosition(fs){
    const {promisify}=process.getBuiltinModule('util');
    const fd=fs.openSync('offset.txt','w+');
    try {
      const out=await promisify(fs.write)(fd,Buffer.from('ab'),0,2,0);
      const chunks=[Buffer.from('cd'),Buffer.from('ef')];
      const vector=await promisify(fs.writev)(fd,chunks,2);
      const first=await promisify(fs.read)(fd,{buffer:Buffer.alloc(1)});
      const large=fs.readSync(fd,Buffer.alloc(1),0,1,2n**53n-1n);
      const target=[Buffer.alloc(1),Buffer.alloc(2)];
      const rest=await promisify(fs.readv)(fd,target);
      return [out.bytesWritten,out.buffer.toString(),vector.bytesWritten,vector.buffer===chunks,
        first.bytesRead,first.buffer.toString(),large,rest.bytesRead,rest.buffers===target,Buffer.concat(target).toString()];
    } finally { fs.closeSync(fd); }
  }
  async function checkPending(fs) {
    fs.writeFileSync('pending.txt','abcdefgh');
    const handle=await fs.promises.open('pending.txt','r');
    const events=[];
    handle.on('close',()=>events.push('close'));
    const reads=[0,2,4].map(position=>handle.read(Buffer.alloc(2),0,2,position));
    const closed=handle.close();
    events.push(handle.fd>=0);
    const data=(await Promise.all(reads)).map(r=>r.buffer.toString());
    await closed;
    return {events,data,fd:handle.fd};
  }
  async function compare(){
    return {pending:await checkPending(fs),life:await checkLifetime(fs),reads:await checkReads(fs),position:await checkPosition(fs)};
  }
  compare().then(report,e=>report({failure:String(e),stack:e.stack}));
}`;
function run(command:string,args:string[]) {
  const r=spawnSync(command,args,{cwd:dir,encoding:"utf8",timeout:12000,
    env:{...process.env,BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(-640));
  return JSON.parse(JSON.parse(line).payload);
}
try {
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe]);
  assert.equal(ref.failure,undefined,JSON.stringify(ref));
  assert.deepEqual(ref.pending,{events:["close",true],data:["ab","cd","ef"],fd:-1});
  assert.equal(ref.life.length,15);
  assert.ok(ref.life.slice(0,13).every((row:{error:{code:string}})=>row.error.code==="EBADF"));
  assert.deepEqual(ref.life[13],{closeEvents:1,fd:-1});
  assert.deepEqual(ref.life[14],{contents:"first",secondFd:-1});
  assert.deepEqual(ref.reads.callback,{bytesRead:11,size:16384,inline:false});
  assert.equal(ref.reads.trace.length,7);
  assert.deepEqual(ref.position,[2,"ab",4,true,1,"a",0,3,true,"bcd"]);
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",closedMethods:13,reads:ref.reads.trace.length,position:ref.position}));
} finally {rmSync(dir,{recursive:true,force:true})}
