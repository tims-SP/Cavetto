// Explicit Node entry, not the browser shim.
const {WebSocketServer}=require('./node_modules/ws/index.js');
const handler=(req,res)=>{res.statusCode=404;res.end()};
const server=process.env.BENCH_TLS==='1'?require('https').createServer(globalThis.cavettoEmit?{}:{cert:require('fs').readFileSync(process.env.BENCH_TLS_CERT),key:require('fs').readFileSync(process.env.BENCH_TLS_KEY)},handler):require('http').createServer(handler);
const wss=new WebSocketServer({server,perMessageDeflate:false,maxPayload:1024*1024});
wss.on('connection',ws=>{ws.on('error',()=>{});ws.on('message',(data,isBinary)=>{ws.send(data,{binary:isBinary})})});
require('./r5-serve.cjs')(server);
