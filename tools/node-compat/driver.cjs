// App code uses original npm driver packages; only builtin Node imports are resolved to the host adapter.
const cfg=process.env,mode=cfg.BENCH_DRIVER||'redis',host='127.0.0.1',port=+cfg.BENCH_PORT,pass=cfg.BENCH_PASSWORD||'isolated-lab-only',count=+(cfg.BENCH_CONNECTIONS||1000),tls=cfg.BENCH_TLS==='1',rev=cfg.BENCH_REVOKE==='1';
const state=(v)=>cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));
cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
let errors=0;
async function connect(){
 if(mode==='redis'){const c=require('redis').createClient({password:pass,socket:{host,port,tls,ca:cfg.BENCH_HOST_CA||undefined,rejectUnauthorized:true,reconnectStrategy:false,connectTimeout:15000}});c.on('error',()=>errors++);await c.connect();return{query:()=>c.ping(),slow:()=>c.blPop('cavetto-never-present',0),close:()=>c.destroy()}}
 if(mode==='pg'){const {Client}=require('pg');const c=new Client({host,port,user:'lab',database:'postgres',password:pass,ssl:tls?{ca:cfg.BENCH_HOST_CA||undefined,rejectUnauthorized:true}:false,connectionTimeoutMillis:15000});c.on('error',()=>errors++);await c.connect();return{query:async()=>String((await c.query('SELECT 42 AS value')).rows[0].value),slow:()=>c.query('SELECT pg_sleep(30)'),close:()=>c.end()}}
 const c=await require('mysql2/promise').createConnection({host,port,user:'lab',database:'lab',password:pass,ssl:tls?{ca:cfg.BENCH_HOST_CA||undefined,rejectUnauthorized:true}:undefined,connectTimeout:15000,disableEval:true});c.on('error',()=>errors++);return{query:async()=>String((await c.query('SELECT 42 AS value'))[0][0].value),slow:()=>c.query('SELECT SLEEP(30)'),close:()=>c.end()}
}
(async()=>{let list=[];const start=performance.now();try{
 list=await Promise.all(Array.from({length:count},connect));const connect_ms=performance.now()-start,t=performance.now();
 const vals=await Promise.all(list.map(c=>c.query()));if(!vals.every(v=>v===(mode==='redis'?'PONG':'42')))throw Error('query mismatch');
 const query_ms=performance.now()-t;
 if(rev){const proceed=new Promise(resolve=>{globalThis.__cavettoReceive=()=>{resolve();return JSON.stringify({accepted:true})}});state({status:'QUERIES_DONE',connections:count});await proceed;const outstanding=Promise.allSettled(list.map(c=>c.slow()));await new Promise(resolve=>setTimeout(resolve,150));state({status:'READY_TO_REVOKE',connections:count,connect_ms,query_ms});const results=await outstanding;const rejected=results.filter(r=>r.status==='rejected').length;if(rejected!==count)throw Error('revocation did not reject every request: '+rejected);let denied=false;try{await connect()}catch(e){denied=String(e).includes('EACCES')||e.code==='EACCES'}if(!denied)throw Error('fresh connection not denied');state({status:'PASS',driver:mode,connections:count,rejected,connect_ms,query_ms,errors});}
 else{await Promise.all(list.map(c=>c.close()));state({status:'PASS',driver:mode,connections:count,connect_ms,query_ms,errors});}
 }catch(e){state({status:'FAIL',error:String(e),stack:e.stack,errors});await Promise.allSettled(list.map(c=>c.close()));}})();
