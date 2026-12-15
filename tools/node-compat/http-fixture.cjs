// Trusted fixture server, not Cavetto code, bound only to loopback.
const http=require('node:http'),https=require('node:https'),fs=require('node:fs'),zlib=require('node:zlib');
const port=Number(process.env.FIXTURE_PORT||18181);
const compressed=zlib.gzipSync(Buffer.from(JSON.stringify({value:42,kind:'real-node-http'})));
function handler(req,res){
 if(req.url!=='/gzip'){res.statusCode=404;res.end('not found');return}
 res.setHeader('content-type','application/json');
 res.setHeader('content-encoding','gzip');
 // Use two chunks and Node's real chunked response framing.
 res.write(compressed.subarray(0,5));res.end(compressed.subarray(5));
}
const server=process.env.FIXTURE_TLS==='1'?https.createServer({key:fs.readFileSync(process.env.FIXTURE_KEY),cert:fs.readFileSync(process.env.FIXTURE_CERT)},handler):http.createServer(handler);
server.listen(port,'127.0.0.1',()=>console.log('READY '+port));
