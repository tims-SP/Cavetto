const http=require('http'),https=require('https');
module.exports=async function(handler,ready,framework){
 const state=v=>globalThis.cavettoEmit?cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]])):console.log(JSON.stringify(v));
 if(globalThis.cavettoEmit)cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
 try{
  const tls=process.env.BENCH_TLS==='1';
  const server=typeof handler==='function'?(tls?https.createServer(globalThis.cavettoEmit?{}:{cert:require('fs').readFileSync(process.env.BENCH_TLS_CERT),key:require('fs').readFileSync(process.env.BENCH_TLS_KEY)},handler):http.createServer(handler)):handler;
  if(ready)await ready();
  server.on('error',e=>state({status:'ERROR',error:String(e.stack||e)}));
  if(framework){await framework.listen({host:'127.0.0.1',port:0});state({status:'LISTENING',port:server.address().port})}else server.listen({host:'127.0.0.1',port:0},()=>state({status:'LISTENING',port:server.address().port}));
 }catch(e){state({status:'ERROR',error:String(e.stack||e)})}
};
