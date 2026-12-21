// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {execFile} from "node:child_process";
import {once} from "node:events";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {createServer} from "node:http";
import {createRequire} from "node:module";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {promisify} from "node:util";

const executable=process.argv[2];
if(!executable || process.versions.node!=="24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-websocket-"));
const probe=join(dir,"client.cjs");
const server=createServer();
const {WebSocketServer}=createRequire(import.meta.url)("ws");
const echo=new WebSocketServer({server,path:"/echo",perMessageDeflate:false});
interface Peer {
  on(type:"message",fn:(data:Buffer,binary:boolean)=>void):void;
  send(data:Buffer,options:{binary:boolean}):void;
  ping():void;
  close(code:number,reason:string):void;
}
echo.on("connection",(socket:Peer,request:{url:string})=>{
  if(request.url.endsWith("&remote=1")) return socket.close(4001,"remote");
  socket.ping();
  socket.on("message",(data,binary)=>socket.send(data,{binary}));
});
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const addr=server.address();
  assert.ok(addr && typeof addr==="object");
  const port=String(addr.port);
  const url="ws://127.0.0.1:"+addr.port+"/echo?client=1";
  writeFileSync(probe,String.raw`{
    const assert=process.getBuiltinModule("assert").strict;
    const url=${JSON.stringify(url)};
    for(const args of [["bad"],[url+"#"],[url,["X","x"]],[url,["a b"]]]) {
      assert.throws(()=>new WebSocket(...args),{name:"SyntaxError"});
    }
    const socket=new WebSocket(url,["echo","alt"]);
    assert.equal(socket.readyState,WebSocket.CONNECTING);
    assert.equal(socket.binaryType,"blob");
    assert.throws(()=>socket.send("x"),{name:"InvalidStateError"});
    assert.throws(()=>socket.close(2000),{name:"InvalidAccessError"});
    assert.throws(()=>socket.close(3000,"é".repeat(62)),{name:"SyntaxError"});
    const log=[];
    const bytes=new Uint8Array(131071);
    bytes[65535]=123;
    bytes[131070]=255;
    socket.onopen=e=>{
      assert.equal(e.target,socket);
      assert.equal(socket.readyState,socket.OPEN);
      assert.equal(socket.protocol,"echo");
      assert.equal(socket.url,url);
      socket.send("你好!");
      socket.send(new Blob(["abc"]));
      socket.send(bytes);
      socket.send("");
      bytes.fill(0);
    };
    socket.onerror=e=>{throw e.error||Error("WebSocket error");};
    socket.addEventListener("message",e=>{
      assert.ok(e instanceof MessageEvent);
      assert.equal(e.origin,new URL(url).origin);
      if(!log.length) assert.equal(e.data,"你好!");
      if(log.length===1){
        assert.ok(e.data instanceof Blob);
        assert.equal(e.data.size,3);
        socket.binaryType="arraybuffer";
      }
      if(log.length===2){
        assert.ok(e.data instanceof ArrayBuffer);
        const copy=new Uint8Array(e.data);
        assert.deepEqual([copy.length,copy[65535],copy[131070]],[131071,123,255]);
      }
      log.push(typeof e.data==="string"?e.data:e.data.size??e.data.byteLength);
      if(log.length===4) socket.close(3012,"完成");
    });
    socket.onclose=e=>{
      assert.ok(e instanceof CloseEvent);
      assert.equal(socket.readyState,WebSocket.CLOSED);
      assert.equal(socket.bufferedAmount,0);
      assert.deepEqual([e.code,e.reason,e.wasClean],[3012,"完成",true]);
      assert.deepEqual(log,["你好!",3,131071,""]);
      const peer=new WebSocket(url+"&remote=1");
      peer.onclose=close=>{
        assert.deepEqual([close.code,close.reason,close.wasClean],[4001,"remote",true]);
        const output=JSON.stringify({status:"PASS",log,code:e.code,remote:close.code});
        if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",output],["insert",1,2,null]]));
        else console.log("result="+output);
      };
    };
  }`);
  async function run(cmd:string,args:string[]) {
    const {stdout,stderr}=await promisify(execFile)(cmd,args,{cwd:dir,timeout:12000,env:{...process.env,BENCH_PORT:port,BENCH_DENY:"0"}});
    const output=stdout.match(/^result=(\{.*\})$/m)?.[1];
    assert.ok(output,(stdout+stderr).slice(0,1000));
    return JSON.parse(output) as {status:string};
  }
  const reference=await run(process.execPath,[probe]);
  const actual=await run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(reference.status,"PASS");
  assert.deepEqual(actual,reference);
  console.log(JSON.stringify(actual));
} finally {
  for(const client of echo.clients) client.terminate();
  echo.close();
  server.close();
  rmSync(dir,{recursive:true,force:true});
}
