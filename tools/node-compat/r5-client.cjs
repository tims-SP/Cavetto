// External Node client, same workload for Core and Node reference.
const assert=require('node:assert/strict'),http=require(process.env.BENCH_TLS==='1'?'node:https':'node:http'),fs=require('node:fs'),net=require('node:net');
const port=Number(process.argv[2]),framework=process.argv[3],revoke=process.argv[4],count=Number(process.env.BENCH_CONNECTIONS||1000);
const expected=n=>({framework,n,...(process.env.BENCH_R6_CONTEXT==='1'?{context:true}:{})});
const agent=new http.Agent({keepAlive:true,maxSockets:count,maxFreeSockets:count,...(process.env.BENCH_TLS==='1'?{ca:fs.readFileSync(process.env.BENCH_TLS_CERT)}:{})});
function request(path,method='GET',payload){return new Promise((resolve,reject)=>{
 const start=performance.now(),r=http.request({host:'127.0.0.1',port,path,method,agent,headers:payload?{'content-type':'application/octet-stream','content-length':payload.length}:{}},res=>{const parts=[];res.on('data',x=>parts.push(x));res.on('error',reject);res.on('end',()=>resolve({status:res.statusCode,data:Buffer.concat(parts),ms:performance.now()-start}))});
 r.setTimeout(15000,()=>r.destroy(Error('request timeout')));r.on('error',reject);r.end(payload)
})}
(async()=>{
 if(process.env.BENCH_TLS==='1')await assert.rejects(new Promise((resolve,reject)=>{const r=http.get({host:'127.0.0.1',port,path:'/probe?n=untrusted',agent:false},resolve);r.on('error',reject)}),e=>['DEPTH_ZERO_SELF_SIGNED_CERT','SELF_SIGNED_CERT_IN_CHAIN','UNABLE_TO_VERIFY_LEAF_SIGNATURE'].includes(e.code));
 const sample=await request('/probe?n=before');assert.equal(sample.status,200);assert.deepEqual(JSON.parse(sample.data),expected('before'));
 const payload=Buffer.from(Array.from({length:65536},(_,i)=>i%256));const echo=await request('/echo','POST',payload);assert.equal(echo.status,200);assert(echo.data.equals(payload));
 const rounds=[];
 for(let j=0;j<2;j++){
  const start=performance.now(),results=await Promise.all(Array.from({length:count},(_,i)=>request('/probe?n='+i)));for(let i=0;i<results.length;i++){assert.equal(results[i].status,200);assert.deepEqual(JSON.parse(results[i].data),expected(String(i)))}
  const ms=performance.now()-start,lat=results.map(x=>x.ms).sort((a,b)=>a-b);rounds.push({count,ms,qps:count*1000/ms,p50:lat[Math.floor(count*.5)],p99:lat[Math.floor(count*.99)],freeSockets:Object.values(agent.freeSockets).reduce((n,a)=>n+a.length,0)})
 }
 if(revoke){
  // Wait for an actual in-flight response, then revoke from trusted Rust.
  let closedResolve;const closed=new Promise(r=>closedResolve=r);
  const held=new Promise((resolve,reject)=>{const r=http.request({host:'127.0.0.1',port,path:'/hold',agent},res=>{res.on('data',resolve);res.on('aborted',closedResolve);res.on('error',closedResolve);res.on('close',closedResolve)});r.on('error',e=>{closedResolve();reject(e)});r.end()});
  await held;fs.writeFileSync(revoke,'revoke');
  await Promise.race([closed,new Promise((_,rej)=>{const t=setTimeout(()=>rej(Error('held connection not closed')),5000);t.unref()})]);
  await new Promise(r=>setTimeout(r,50));await assert.rejects(request('/probe?n=after'));
  await new Promise((resolve,reject)=>{const s=net.connect(port,'127.0.0.1');s.on('error',resolve);s.on('connect',()=>{s.destroy();reject(Error('listener still accepting'))})});
 }
 console.log(JSON.stringify({framework,rounds,echo:payload.length,revoked:!!revoke}));agent.destroy()
})().catch(e=>{console.error(e);agent.destroy();process.exitCode=1})
