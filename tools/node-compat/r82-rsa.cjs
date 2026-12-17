const crypto=require('crypto'),jose=require('jose'),nodeJose=require('node-jose');
const core=typeof cavettoEmit==='function';
if(core)cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
const status=v=>{if(core)cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));else{console.log(JSON.stringify(v));if(v.status!=='PASS')process.exitCode=1}};
require('./r82-rsa-workload.cjs')(crypto,jose,nodeJose).then(v=>status({status:'PASS',...v}),e=>status({status:'FAIL',error:String(e),stack:e.stack}));
