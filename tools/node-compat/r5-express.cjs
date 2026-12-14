const express=require('express');
const app=express();
app.use(express.raw({type:'application/octet-stream',limit:'1mb'}));
app.get('/probe',(req,res)=>res.json({framework:'express',n:req.query.n}));
app.post('/echo',(req,res)=>res.type('application/octet-stream').send(req.body));
app.get('/hold',(req,res)=>{res.write('hold');});
require('./r5-serve.cjs')(app);
