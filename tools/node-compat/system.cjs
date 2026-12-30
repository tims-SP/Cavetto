// Spec: docs/specs/node-compat.md. Keep paths in the application namespace.
const {rpc}=require('./bridge.cjs');
module.exports=function install(os,proc) {
 const arch=rpc('architecture');
 Object.defineProperty(proc,'arch',{value:arch,enumerable:true,configurable:true});
 Object.assign(os,{
  arch:()=>proc.arch,availableParallelism:()=>rpc('parallelism'),
  tmpdir(){
   const dir=proc.env.TMPDIR||proc.env.TMP||proc.env.TEMP||'/tmp';
   return dir.length>1&&dir.endsWith('/')?dir.slice(0,-1):dir;
  },
 });
 Object.defineProperty(os,'devNull',{value:'/dev/null',configurable:true,enumerable:true,writable:false});
 Object.defineProperty(os,'EOL',{value:'\n',configurable:true,enumerable:true,writable:false});
 function installPrimitive(fn){
  Object.defineProperty(fn,Symbol.toPrimitive,{value:()=>fn(),configurable:true,enumerable:true,writable:true});
 }
 for(const name of ['arch','availableParallelism','tmpdir'])installPrimitive(os[name]);
 if(typeof proc.getuid!=='function')return;
 Object.assign(proc,require('./process-credentials.ts').credentials());
 proc.execve=require('./process-execve.ts').execve;
 const info=rpc('os_info');
 Object.defineProperty(proc,'platform',{value:'linux',writable:false,configurable:true,enumerable:true});
 os.platform=()=>proc.platform;
 proc.umask=require('./fs-metadata.ts').umask;
 proc.umask(info.umask);
 const {machineInfo,processMetrics}=require('./process-metrics.ts');
 Object.assign(os,machineInfo);
 Object.assign(proc,processMetrics);
 const {api:report,uncaught}=require('./process-report.ts').createReport();
 require('./exception-capture.ts').installReporter(uncaught);
 Object.defineProperty(proc,'report',{configurable:true,enumerable:true,get:()=>report});
 for(const name of ['pid','ppid'])Object.defineProperty(proc,name,{value:info[name],enumerable:true,configurable:true});
 for(const name of ['euid','gid','egid','groups'])proc['get'+name]=()=>rpc('process_ids')[name];
 for(const name of ['machine','type','release','version'])os[name]=()=>info[name];
 for(const name of ['uptime','totalmem','loadavg'])os[name]=()=>rpc('os_stats')[name];
 for(const name of ['hostname','homedir','release','type','endianness','platform',
                    'machine','version','uptime','freemem','totalmem']){
  installPrimitive(os[name]);
 }
};
