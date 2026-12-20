// Spec: docs/specs/node-compat.md
// The Linux adapter currently provides primary-side state and Worker wrappers.
// Creating an isolated process with an IPC channel is a separate host feature.
import {EventEmitter} from "node:events";

type Channel=EventEmitter & {
  connected:boolean;
  exitCode:number|null;
  signalCode:string|null;
  disconnect():void;
  kill(signal?:string):boolean;
  send(...args:unknown[]):boolean;
};
type Options={id?:number,state?:string,process?:Channel};
class ClusterWorker extends EventEmitter {
  exitedAfterDisconnect:boolean|undefined;
  state:string;
  id:number;
  declare process:Channel;
  constructor(options?:Options) {
    super();
    this.state=options?.state||"none";
    this.id=options?.id||0;
    if(options?.process) {
      this.process=options.process;
      this.process.on("error",error=>this.emit("error",error));
      this.process.on("message",(...args)=>this.emit("message",...args));
    }
  }
  isDead(){return this.process.exitCode!=null || this.process.signalCode!=null;}
  isConnected(){return this.process.connected;}
  send(...args:unknown[]){return this.process.send(...args);}
  disconnect(){
    this.exitedAfterDisconnect=true;
    if(this.isConnected()) this.process.disconnect();
    return this;
  }
  destroy(signal="SIGTERM"){
    if(this.isDead()) return;
    if(!this.isConnected()) {this.process.kill(signal);return;}
    this.process.once("disconnect",()=>this.process.kill(signal));
    this.disconnect();
  }
  kill(signal?:string){this.destroy(signal);}
}
const Worker=new Proxy(ClusterWorker,{
  apply(target,_receiver,args){return Reflect.construct(target,args);}
});
Object.defineProperty(ClusterWorker,"name",{value:"Worker",configurable:true});
Object.defineProperty(ClusterWorker.prototype,"constructor",{value:Worker,writable:true,configurable:true});

type Settings={exec?:string|undefined,args?:string[],execArgv?:string[],silent?:boolean};
function setupPrimary(options:Settings={}) {
  const settings={args:process.argv.slice(2),exec:process.argv[1],execArgv:process.execArgv,
    silent:false,...cluster.settings,...options};
  cluster.settings=settings;
  process.nextTick(()=>cluster.emit("setup",settings));
}
function disconnect(callback?:()=>void) {
  const workers=Object.values(cluster.workers);
  if(!workers.length) {
    if(callback) process.nextTick(callback);
    return;
  }
  let remaining=workers.length;
  const finished=()=>{if(!--remaining && callback) process.nextTick(callback);};
  for(const worker of workers) {
    if(!worker.isConnected()) {finished();continue;}
    worker.once("disconnect",finished);
    worker.disconnect();
  }
}

export const cluster=Object.assign(new EventEmitter(),{
  Worker,isWorker:false,isMaster:true,isPrimary:true,
  settings:{} as Settings,workers:{} as Record<string,ClusterWorker>,
  SCHED_NONE:1,SCHED_RR:2,schedulingPolicy:process.env.NODE_CLUSTER_SCHED_POLICY==="none"?1:2,
  setupPrimary,setupMaster:setupPrimary,disconnect,
});
