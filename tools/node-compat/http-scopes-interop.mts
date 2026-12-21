// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-http-scopes-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const http = process.getBuiltinModule('http');

(async function () {
  let body = '';
  let firstSocket;
  let reused=true;
  const server = http.createServer((req, res) => {
    if (req.url === '/a') { body += 'a'; }
    if (req.url === '/redirect') { res.writeHead(302, { Location: '/b' }); res.end(); return; }
    let data = '';
    if (req.url === '/b') {
      req.on('data', c => data += c);
      req.on('end', () => { body += 'b:' + data; res.writeHead(200, { 'Content-Type': 'text/plain' }); res.end('ok'); });
      return;
    }
    if (req.url === '/post' && req.method === 'POST') {
      req.on('data', c => data += c);
      req.on('end', () => { body += 'p:' + data + ':h:' + (req.headers.host || ''); res.writeHead(200, { 'Content-Type': 'text/plain' }); res.end('ok'); });
      return;
    }
    res.writeHead(200, { 'Content-Type': 'text/plain' });
    res.end('ok');
  });

  await new Promise(r => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;
  const results = {};
  function req(opts, method, payload) {
    return new Promise((resolve, reject) => {
      const r = http.request({...opts,method}, res => { let d = ''; res.on('data', c => d += c); res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, body: d })); });
      r.on('socket',socket=>{if(!firstSocket) firstSocket=socket;else reused &&= firstSocket===socket;});
      r.on('error', reject);
      if (payload !== undefined) r.write(payload);
      r.end();
    });
  }
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const r1 = await req({ host: '127.0.0.1', port, path: '/a', agent }, 'GET');
  const r2 = await req({ host: '127.0.0.1', port, path: '/post', agent, headers: { Host: 'example.test:' + port } }, 'POST', 'hello');
  results.responses = r1.body==='ok' && r2.body==='ok';
  results.postBody = body.includes('p:hello:');
  results.hostHeader = body.includes('h:example.test:' + port);
  const r3 = await req({ host: '127.0.0.1', port, path: '/redirect', agent }, 'GET');
  results.reuse=!!firstSocket && reused;
  results.redirect = r3.status === 302 && r3.headers.location === '/b';
  results.noAutoRedirect = body === 'ap:hello:h:example.test:' + port;
  let invalidPortCaught = false;
  try { http.request({ host: '127.0.0.1', port: -1, path: '/' }); } catch (e) { invalidPortCaught = true; results.portError = e.code; }
  results.invalidPortSync = invalidPortCaught;
  await new Promise(r => { agent.destroy(); server.close(r); });
  finish(results);
})().catch(e=>finish({error:String(e)}));
function finish(value) {
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(value)});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else{
  console.log("result="+answer);
}}`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_OFFICIAL_LISTEN:"1"}});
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
  assert.deepStrictEqual(ref,{reuse:true,responses:true,postBody:true,hostHeader:true,redirect:true,noAutoRedirect:true,portError:"ERR_SOCKET_BAD_PORT",invalidPortSync:true});
  assert.deepStrictEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(ref).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
