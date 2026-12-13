const t=require('./timers.cjs');
function setTimeout(ms,value,options={}){return new Promise((resolve,reject)=>{const s=options.signal;if(s?.aborted)return reject(s.reason||Error('aborted'));const finish=()=>{s?.removeEventListener('abort',abort);resolve(value)};const id=t.setTimeout(finish,ms);const abort=()=>{t.clearTimeout(id);reject(s.reason||Error('aborted'))};s?.addEventListener('abort',abort,{once:true})})}
module.exports={setTimeout,setImmediate:(value,options)=>setTimeout(1,value,options),scheduler:{wait:setTimeout,yield:()=>setTimeout(1)}};
