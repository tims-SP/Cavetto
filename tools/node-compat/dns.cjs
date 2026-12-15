const {taskAsync}=require('./bridge.cjs');
let order='verbatim';
function options(o){if(typeof o==='number')o={family:o};o=o||{};if(![0,4,6,undefined].includes(o.family))throw Object.assign(TypeError('invalid family'),{code:'ERR_INVALID_ARG_VALUE'});return o}
async function lookupPromise(host,o){o=options(o);if(typeof host!=='string')throw Object.assign(TypeError('hostname required'),{code:'ERR_INVALID_ARG_TYPE'});const rows=await taskAsync('dns.lookup',[host,o.family||0]);const chosen=o.order||(o.verbatim===false?'ipv4first':order);if(chosen==='ipv4first')rows.sort((a,b)=>a.family-b.family);if(chosen==='ipv6first')rows.sort((a,b)=>b.family-a.family);return o.all?rows:rows[0];}
function lookup(host,o,cb){if(typeof o==='function'){cb=o;o={}}if(typeof cb!=='function')throw TypeError('callback required');lookupPromise(host,o).then(v=>Array.isArray(v)?cb(null,v):cb(null,v.address,v.family),e=>cb(e))}
function setDefaultResultOrder(s){if(!['verbatim','ipv4first','ipv6first'].includes(s))throw Object.assign(TypeError('invalid order'),{code:'ERR_INVALID_ARG_VALUE'});order=s}
// Node public error-name constants are pure values and shared by both exports.
const codes=Object.fromEntries('NODATA FORMERR SERVFAIL NOTFOUND NOTIMP REFUSED BADQUERY BADNAME BADFAMILY BADRESP CONNREFUSED TIMEOUT EOF FILE NOMEM DESTRUCTION BADSTR BADFLAGS NONAME BADHINTS NOTINITIALIZED LOADIPHLPAPI ADDRGETNETWORKPARAMS CANCELLED'.split(' ').map(k=>[k,k==='EOF'?k:'E'+k]));
module.exports={...codes,lookup,promises:{...codes,lookup:lookupPromise,setDefaultResultOrder,getDefaultResultOrder:()=>order},setDefaultResultOrder,getDefaultResultOrder:()=>order};
