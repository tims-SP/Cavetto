const fastify=require('fastify')({logger:false,...(process.env.BENCH_TLS==='1'?{https:globalThis.cavettoEmit?{}:{cert:require('fs').readFileSync(process.env.BENCH_TLS_CERT),key:require('fs').readFileSync(process.env.BENCH_TLS_KEY)}}:{})});
fastify.get('/probe',async req=>({framework:'fastify',n:req.query.n}));
fastify.addContentTypeParser('application/octet-stream',{parseAs:'buffer'},(req,body,done)=>done(null,body));
fastify.post('/echo',(req,reply)=>reply.type('application/octet-stream').send(req.body));
fastify.get('/hold',(req,reply)=>{reply.hijack();reply.raw.write('hold');});
require('./r5-serve.cjs')(fastify.server,null,fastify);
