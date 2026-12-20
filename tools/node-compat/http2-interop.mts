// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-http2-"));
const probe = join(dir,"http2.cjs");
const script = String.raw`{
  let reported=false;
  const report = value => {
    if(reported) throw Error(JSON.stringify(value));
    reported=true;
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  const h2=process.getBuiltinModule("http2");
  const {duplexPair}=process.getBuiltinModule("stream");
  const [left,right]=duplexPair({highWaterMark:1024});
  const preface=[];
  const write=left._write;
  left._write=function(chunk,encoding,done) {
    if(preface.length<24) preface.push(...chunk.subarray(0,24-preface.length));
    write.call(this,chunk,encoding,done);
  };
  const observed={status:"PASS",requests:[],responses:[],closed:[]};
  const server=h2.performServerHandshake(right);
  const client=h2.connect("http://no-dns.invalid", {
    createConnection(url) { observed.url=url.href;return left; },
  });
  function fail(error) { report({status:"FAIL",error:String(error)}); }
  for (const session of [client,server]) {
    session.on("error",fail);
    session.once("close",()=>{
      observed.closed.push(session.type);
      if(observed.closed.length===2) {
        observed.closed.sort();
        observed.preface=Buffer.from(preface).toString();
        report(observed);
      }
    });
  }
  function finish() {
    if (observed.requests.length === 3 && observed.responses.length === 4) {
      server.close();
      client.close();
    }
  }
  server.on("stream",(stream,headers)=>{
    let length=0;
    stream.on("error",fail);
    // Reject a body larger than the initial window without reading it.
    if (headers[":path"] === "/4") {
      stream.respond({":status": 400});
      stream.end();
      return;
    }
    stream.on("data",chunk=>length+=chunk.length);
    stream.on("end",()=>{
      observed.requests.push([stream.id,headers[":path"],length,stream.session===server]);
      if (headers[":path"] === "/3") return finish();
      stream.respond({":status":201});
      stream.end("ok-"+length);
    });
    // End the response while the request still spans multiple DATA frames.
    if (headers[":path"] === "/3") {
      stream.respond({":status":202});
      stream.end("early");
    }
  });
  function send(n) {
    const req=client.request({":method":"POST",":path":"/"+n});
    let body="",status;
    req.on("error",fail);
    req.on("response",headers=>{status=headers[":status"];});
    req.on("data",chunk=>body+=chunk);
    req.on("end",()=>{
      observed.responses.push([req.id,status,body]);
      if (n < 4) send(n + 1);
      else finish();
    });
    req.end(Buffer.alloc(n === 4 ? 192 * 1024 : n * 20000, n));
  }
  send(1);
}`;
type Packet = {status:string;preface:string;requests:unknown[];responses:unknown[]};
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, BENCH_DENY:"1", BENCH_OFFICIAL_LISTEN:"0"}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(JSON.parse(output).payload) as Packet;
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return packet;
}
try {
  writeFileSync(probe,script);
  const ref = run(process.execPath,[probe]);
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(ref.preface,"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
  assert.deepEqual(ref.requests,[[1,"/1",20000,true],[3,"/2",40000,true],[5,"/3",60000,true]]);
  assert.deepEqual(ref.responses,[[1,201,"ok-20000"],[3,201,"ok-40000"],[5,202,"early"],[7,400,""]]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify(actual));
} finally { rmSync(dir,{recursive:true,force:true}); }
