const {WebSocket}=require('ws'),assert=require('node:assert/strict'),fs=require('node:fs'),net=require('node:net');
const port=Number(process.argv[2]),revoke=process.argv[4],count=Number(process.env.BENCH_CONNECTIONS||1000),tls=process.env.BENCH_TLS==='1',url=(tls?'wss':'ws')+'://127.0.0.1:'+port;
const sockets=[],lat=[],payload=Buffer.from(Array.from({length:4096},(_,i)=>i%256));
function connect(){return new Promise((resolve,reject)=>{const start=performance.now(),s=new WebSocket(url,{perMessageDeflate:false,handshakeTimeout:15000,...(tls?{ca:fs.readFileSync(process.env.BENCH_TLS_CERT)}:{})});sockets.push(s);s.once('error',reject);s.once('open',()=>{lat.push(performance.now()-start);resolve(s)})})}
function echo(s,data){return new Promise((resolve,reject)=>{const start=performance.now();const t=setTimeout(()=>reject(Error('echo deadline')),15000);s.once('error',reject);s.once('message',(v,b)=>{clearTimeout(t);assert(b);assert(v.equals(data));resolve(performance.now()-start)});s.send(data,{binary:true},e=>{if(e)reject(e)})})}
(async()=>{
 const start=performance.now();await Promise.all(Array.from({length:count},connect));const open_ms=performance.now()-start;
 const rounds=[];for(let j=0;j<2;j++){const t=performance.now(),ms=await Promise.all(sockets.map(s=>echo(s,payload)));const elapsed=performance.now()-t;ms.sort((a,b)=>a-b);rounds.push({count,ms:elapsed,qps:count*1000/elapsed,p50:ms[Math.floor(count*.5)],p99:ms[Math.floor(count*.99)]})}
 lat.sort((a,b)=>a-b);
 if(revoke){const closing=Promise.all(sockets.map(s=>new Promise(r=>s.once('close',r))));fs.writeFileSync(revoke,'revoke');await Promise.race([closing,new Promise((_,rej)=>{const t=setTimeout(()=>rej(Error('websockets not revoked')),5000);t.unref()})]);await assert.rejects(connect());}
 else await Promise.all(sockets.map(s=>new Promise(r=>{s.once('close',r);s.close()})));
 console.log(JSON.stringify({framework:'ws',count,open_ms,open_p99:lat[Math.floor(count*.99)],rounds,echo:payload.length,revoked:!!revoke}));
})().catch(e=>{console.error(e);for(const s of sockets)s.terminate();process.exitCode=1})
