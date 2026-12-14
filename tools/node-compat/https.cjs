const http=require('./http.cjs');
class Agent extends http.Agent{constructor(o){super(o);this.protocol='https:';this.defaultPort=443}}
const globalAgent=new Agent();
const request=(input,o,cb)=>{if(typeof o==='function'){cb=o;o={}}return http.requestFor('https:',input,{agent:globalAgent,...o},cb)};
function get(...args){const r=request(...args);r.end();return r}
class Server extends http.Server{constructor(options,listener){if(options?.key||options?.cert||options?.pfx)throw Object.assign(Error('TLS identity must be installed by the host'),{code:'EACCES'});super(options,listener);this._tls=true}}
module.exports={request,get,Agent,globalAgent,Server,createServer:(options,listener)=>new Server(options,listener)};
