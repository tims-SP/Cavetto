const express=require('express');
const app=express();
app.use(express.raw({type:'application/octet-stream',limit:'1mb'}));
const useContext=process.env.BENCH_R6_CONTEXT==='1';
if(useContext){
 const {AsyncLocalStorage}=require('async_hooks'),als=new AsyncLocalStorage(),log=new AsyncLocalStorage();
 app.use((req,res,next)=>als.run(req.query.n,()=>log.run('request:'+req.query.n,next)));
 app.get('/probe',async(req,res)=>{await Promise.resolve();await new Promise(r=>setTimeout(r,1));if(als.getStore()!==req.query.n||log.getStore()!=='request:'+req.query.n)throw Error('async context contamination');res.json({framework:'express',n:als.getStore(),context:true})});
}else app.get('/probe',(req,res)=>res.json({framework:'express',n:req.query.n}));
app.post('/echo',(req,res)=>res.type('application/octet-stream').send(req.body));
app.get('/hold',(req,res)=>{res.write('hold');});
require('./r5-serve.cjs')(app);
