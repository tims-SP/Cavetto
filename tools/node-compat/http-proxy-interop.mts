// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const [, ,exe,checkout]=process.argv;
if(!exe||!checkout||process.versions.node!=="24.24.0") throw Error("Expected node_async, Node checkout and Node.js 24.24.0");
const dir=mkdtempSync(join(tmpdir(),"cavetto-proxy-"));
const probe=join(dir,"probe.cjs");
const key=(file:string)=>readFileSync(join(checkout,"test/fixtures/keys",file),"utf8");
const cert=key("rsa_cert.crt"),privateKey=key("rsa_private.pem");
try {
  writeFileSync(probe,String.raw`{
    const http=process.getBuiltinModule("http");
    const https=process.getBuiltinModule("https");
    const net=process.getBuiltinModule("net");
    const assert=process.getBuiltinModule("assert").strict;
    const cert=${JSON.stringify(cert)},key=${JSON.stringify(privateKey)};
    const host="127.0.0.1";
    const original=http.globalAgent,secure=https.globalAgent;
    for(const bad of [null,[],true,()=>{}]) assert.throws(()=>http.setGlobalProxyFromEnv(bad),{code:"ERR_INVALID_ARG_TYPE"});
    assert.throws(()=>http.setGlobalProxyFromEnv({HTTP_PROXY:"http://ok",HTTPS_PROXY:"not-a-url"}),{code:"ERR_PROXY_INVALID_CONFIG"});
    assert.equal(http.globalAgent,original);
    for(const bad of [null,{},1n,true,"1"]) assert.throws(()=>http.setMaxIdleHTTPParsers(bad),{code:"ERR_INVALID_ARG_TYPE"});
    for(const bad of [-1,0,Infinity,NaN,1.2]) assert.throws(()=>http.setMaxIdleHTTPParsers(bad),{code:"ERR_OUT_OF_RANGE"});
    http.setMaxIdleHTTPParsers(Number.MAX_SAFE_INTEGER);
    http.setMaxIdleHTTPParsers(1);
    const origin=http.createServer((req,res)=>{
      assert.equal(req.headers["proxy-authorization"],undefined);
      res.end("direct");
    });
    const tls=https.createServer({cert,key},(req,res)=>{
      assert.equal(req.headers["proxy-authorization"],undefined);
      res.end("secure");
    });
    const proxy=net.createServer(socket=>{
      let text="";
      function header(data){
        text+=data.toString();
        if(!text.includes("\r\n\r\n")) return;
        socket.removeListener("data",header);
        assert.match(text,/\r\nProxy-Authorization: Basic dTpw\r\n/i);
        if(text.startsWith("CONNECT ")){
          assert.ok(text.startsWith("CONNECT "+host+":"+tls.address().port+" HTTP/1.1"));
          const upstream=net.connect(tls.address().port,host,()=>{
            socket.write("HTTP/1.1 200 Connection Established\r\n\r\n");
            upstream.pipe(socket);
            socket.pipe(upstream);
          });
          return;
        }
        assert.ok(text.startsWith("GET http://"+host+":"+origin.address().port+"/hello?q=1 HTTP/1.1"),text);
        socket.end("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nproxy");
      }
      socket.on("data",header);
    });
    function listen(s){return new Promise(resolve=>s.listen(0,host,resolve));}
    function get(encrypted=false){
      return new Promise((resolve,reject)=>{
        const api=encrypted?https:http;
        const options={host,port:(encrypted?tls:origin).address().port,path:"/hello?q=1"};
        if(encrypted) Object.assign(options,{ca:cert,servername:"localhost"});
        api.get(options,res=>{
          let body="";
          res.on("data",chunk=>body+=chunk);
          res.on("end",()=>resolve(body));
        }).on("error",reject);
      });
    }
    async function test(){
      await listen(origin);
      await listen(proxy);
      await listen(tls);
      const log=[];
      const url="http://u:p@"+host+":"+proxy.address().port;
      const restore=http.setGlobalProxyFromEnv({http_proxy:url,HTTP_PROXY:"invalid",HTTPS_PROXY:url});
      assert.notEqual(http.globalAgent,original);
      assert.notEqual(https.globalAgent,secure);
      log.push(await get());
      for(const no_proxy of ["*",host+":"+origin.address().port,"127.0.0.0-127.0.0.2"]){
        const reset=http.setGlobalProxyFromEnv({HTTP_PROXY:url,no_proxy});
        log.push(await get());
        reset();
      }
      log.push(await get(),await get(true));
      restore();
      assert.equal(http.globalAgent,original);
      assert.equal(https.globalAgent,secure);
      log.push(await get());
      assert.deepEqual(log,["proxy","direct","direct","direct","proxy","secure","direct"]);
      const output=JSON.stringify({status:"PASS",log});
      if(typeof cavettoEmit==="function") cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",output],["insert",1,2,null]]));
      else console.log("result="+output);
    }
    test().finally(()=>{origin.close();tls.close();proxy.close();});
  }`);
  function run(cmd:string,args:string[]){
    const r=spawnSync(cmd,args,{cwd:dir,encoding:"utf8",timeout:12000,env:{...process.env,
      BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1",BENCH_HOST_CA:cert,BENCH_SERVER_CERT:cert,BENCH_SERVER_KEY:privateKey}});
    const output=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
    assert.ok(r.status===0&&output,(r.stdout+r.stderr+" "+(r.error?.message??"")).slice(0,1200));
    return JSON.parse(output) as {status:string};
  }
  const reference=run(process.execPath,[probe]);
  const actual=run(resolve(exe),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(reference.status,"PASS");
  assert.deepEqual(actual,reference);
  console.log(JSON.stringify(actual));
}finally{rmSync(dir,{recursive:true,force:true});}
