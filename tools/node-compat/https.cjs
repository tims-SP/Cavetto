const http=require('./http.cjs');
class Agent extends http.Agent{constructor(o){super(o);this.protocol='https:';this.defaultPort=443}}
const globalAgent=new Agent();
const request=(input,o,cb)=>{if(typeof o==='function'){cb=o;o={}}return http.requestFor('https:',input,{agent:globalAgent,...o},cb)};
function get(...args){const r=request(...args);r.end();return r}
module.exports={request,get,Agent,globalAgent,createServer(){throw Object.assign(Error('HTTPS server provider not installed'),{code:'ENOTSUP'})}};
