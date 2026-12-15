const Koa=require('koa');
const app=new Koa();
app.use(async ctx=>{
 if(ctx.path==='/probe')ctx.body={framework:'koa',n:ctx.query.n};
 else if(ctx.path==='/echo'){const chunks=[];for await(const part of ctx.req)chunks.push(part);ctx.type='application/octet-stream';ctx.body=Buffer.concat(chunks);}
 else if(ctx.path==='/hold'){ctx.respond=false;ctx.res.statusCode=200;ctx.res.write('hold');}
});
require('./r5-serve.cjs')(app.callback());
