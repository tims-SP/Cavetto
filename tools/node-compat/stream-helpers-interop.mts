// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-stream-helpers-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
function emit(state){
  const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(state)});
  if(typeof cavettoEmit==="function"){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else{
    console.log("result="+answer);
  }
}

async function run(){
  const pairs = [];
  const stream = require("stream");
  const { Readable, Writable, PassThrough } = stream;
  const { promisify } = require("util");

  {
    const c = "public symbol identity";
    const s = Symbol.for("nodejs.util.promisify.custom");
    pairs.push([c, s === promisify.custom]);
  }

  for (const name of ["pipeline", "finished"]) {
    const c = "promises identity " + name;
    const sp = require("stream/promises")[name];
    pairs.push([c, stream.promises[name] === sp, sp === promisify(stream[name]), stream[name][promisify.custom] === sp]);
  }

  {
    const c = "custom callback property honoring user symbol";
    const fn = (streams, cb) => cb(null, {custom:false});
    fn[Symbol.for("nodejs.util.promisify.custom")] = (streams, options) => ({ custom: true, options });
    const wrapped = promisify(fn);
    const result = await wrapped([]);
    pairs.push([c, result && result.custom === true, result && result.options === undefined]);
  }

  for (const cleanup of [true, false]) {
    const c = "finished cleanup " + cleanup;
    const w = new Writable({ write(chunk, enc, cb) { cb(); } });
    const done = stream.promises.finished(w, {cleanup});
    w.end("x");
    await done;
    pairs.push([c, w.listenerCount("end")]);
  }

  {
    const c = "compose from readable async generator";
    async function* gen(source) {
      for await (const chunk of source) {
        yield chunk;
      }
    }
    const src = Readable.from(["a", "b", "c"]);
    const composed = src.compose(gen);
    const flags = {readable: composed.readable, writable: composed.writable};
    const data = await composed.toArray();
    pairs.push([c, flags.readable, flags.writable, data.join("")]);
  }

  {
    const c = "PassThrough compose async generator";
    const pt = new PassThrough({ objectMode: true });
    async function* gen(source) {
      for await (const chunk of source) {
        yield chunk;
      }
    }
    const composed = pt.compose(gen);
    const collected = composed.toArray();
    composed.end("one");
    const data = await collected;
    pairs.push([c, data.length, data[0]]);
  }

  {
    const c = "compose invalid non-writable stream error code";
    let code = null;
    try {
      const src = Readable.from(["a"]);
      src.compose(Readable.from(["b"]));
    } catch (err) {
      code = err && err.code;
    }
    pairs.push([c, code]);
  }

  {
    const c = "finished invalid cleanup 2";
    const w = new Writable({ write(chunk, enc, cb) { cb(); } });
    w.end("x");
    let syncThrew = false;
    let syncCode = null;
    let ret;
    try {
      ret = stream.promises.finished(w, { cleanup: 2 });
    } catch (err) {
      syncThrew = true;
      syncCode = err && err.code;
    }
    let asyncCode = null;
    if (!syncThrew && ret && typeof ret.then === "function") {
      try {
        await ret;
      } catch (err) {
        asyncCode = err && err.code;
      }
    }
    pairs.push([c, syncThrew, syncCode, asyncCode]);
  }
  emit({pairs});
}
run().catch(err=>emit({error:String(err)}));`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:20000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}

try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.ok(!ref.error && !actual.error, JSON.stringify([ref.error,actual.error]));
  assert.equal(ref.pairs.length,10);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:10}));
}finally{rmSync(dir,{recursive:true,force:true})}
