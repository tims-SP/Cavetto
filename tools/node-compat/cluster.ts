// Spec: docs/specs/node-compat.md
// Linux bundled-process adapter for the primary-side cluster API.
import {EventEmitter} from "node:events";
import {spawnCluster,installClusterChild,disconnectWorker} from "./cluster-channel.ts";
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
    if(this.isConnected()) disconnectWorker(this.process);
    this.exitedAfterDisconnect=true;
    if(cluster.isPrimary && cluster.workers[this.id]===this) delete cluster.workers[this.id];
    return this;
  }
  #disconnectThen(finish:()=>void) {
    this.process.once("disconnect",finish);
    try { this.disconnect(); }
    catch(error) {
      this.process.removeListener("disconnect",finish);
      throw error;
    }
  }
  destroy(signal="SIGTERM"){
    if(cluster.isPrimary && cluster.workers[this.id]===this) {this.process.kill(signal);return;}
    if(cluster.isWorker && this.process===process as unknown as Channel) {
      if(!this.isConnected()){process.exit(0);return;}
      this.#disconnectThen(()=>process.exit(0));
      return;
    }
    if(this.isDead()) return;
    if(!this.isConnected()) {this.process.kill(signal);return;}
    this.#disconnectThen(()=>this.process.kill(signal));
  }
  kill(signal?:string){this.destroy(signal);}
}
const Worker=new Proxy(ClusterWorker,{
  apply(target,_receiver,args){return Reflect.construct(target,args);}
});
Object.defineProperty(ClusterWorker,"name",{value:"Worker",configurable:true});
Object.defineProperty(ClusterWorker.prototype,"constructor",{value:Worker,writable:true,configurable:true});

type Settings={exec?:string|undefined,args?:string[],execArgv?:string[],silent?:boolean,stdio?:string[]};
let nextId=1;
function setupPrimary(options:Settings={}) {
  const settings={args:process.argv.slice(2),exec:process.argv[1],execArgv:process.execArgv,
    silent:false,...cluster.settings,...options};
  cluster.settings=settings;
  process.nextTick(()=>cluster.emit("setup",settings));
}
function fork(env?:NodeJS.ProcessEnv) {
  setupPrimary();
  const settings=cluster.settings;
  const file=settings.exec as string;
  const args=settings.args||[];
  const silent=settings.silent===true;
  if(Array.isArray(settings.stdio)){
    if(!settings.stdio.includes("ipc")) throw Object.assign(new Error("Forked processes must have an IPC channel"),{code:"ERR_CHILD_PROCESS_IPC_REQUIRED"});
    if(settings.stdio.length>16 || settings.stdio.indexOf("ipc")!==3) throw Object.assign(new RangeError("Unsupported cluster stdio layout"),{code:"ENOTSUP"});
  }
  const childEnv:NodeJS.ProcessEnv={...process.env,...env};
  const id=nextId++;
  const child=spawnCluster(id,file,args,childEnv,silent,Array.isArray(settings.stdio)?settings.stdio:undefined) as unknown as Channel;
  const worker=new ClusterWorker({id,state:"none",process:child});
  cluster.workers[String(id)]=worker;
  process.nextTick(()=>cluster.emit("fork",worker));
  child.on("voluntaryDisconnect",()=>{worker.exitedAfterDisconnect=true;});
  child.on("listening",address=>{
    worker.state="listening";
    worker.emit("listening",address);
    cluster.emit("listening",worker,address);
  });
  child.on("online",()=>{worker.state="online";worker.emit("online");cluster.emit("online",worker);});
  worker.on("message",(message:unknown,handle:unknown)=>{cluster.emit("message",worker,message,handle);});
  child.once("disconnect",()=>{
    if(worker.isDead() && cluster.workers[id]===worker) delete cluster.workers[id];
    worker.exitedAfterDisconnect=!!worker.exitedAfterDisconnect;
    worker.state="disconnected";
    worker.emit("disconnect");
    cluster.emit("disconnect",worker);
  });
  child.prependListener("error",()=>{if(!child.connected)delete cluster.workers[id];});
  child.once("exit",(code:number|null,signal:string|null)=>{
    if(!worker.isConnected() && cluster.workers[id]===worker) delete cluster.workers[id];
    worker.exitedAfterDisconnect=!!worker.exitedAfterDisconnect;
    worker.state="dead";
    worker.emit("exit",code,signal);
    cluster.emit("exit",worker,code,signal);
  });
  return worker;
}
// A successful request removes the worker from the public registry before
// the peer has drained its servers. Retries must still await those peers.
const disconnecting = new Set<ClusterWorker>();
function disconnect(callback?:()=>void) {
  for (const worker of Object.values(cluster.workers)) {
    if (disconnecting.has(worker) || !worker.isConnected()) continue;
    const closed = () => { disconnecting.delete(worker); };
    disconnecting.add(worker);
    try {
      worker.once("disconnect",closed);
      worker.disconnect();
    } catch (error) {
      disconnecting.delete(worker);
      worker.removeListener("disconnect",closed);
      throw error;
    }
  }
  // Do not attach this call's callback until all sends have succeeded.
  if (!callback) return;
  const pending = Array.from(disconnecting);
  let remaining = pending.length;
  if (!remaining) return process.nextTick(callback);
  const complete = () => { if (!--remaining) process.nextTick(callback); };
  for (const worker of pending) worker.once("disconnect",complete);
}

const childId=installClusterChild();
export const cluster=Object.assign(new EventEmitter(),{
  Worker,isWorker:childId>0,isMaster:childId===0,isPrimary:childId===0,
  settings:{} as Settings,workers:{} as Record<string,ClusterWorker>,
  SCHED_NONE:1,SCHED_RR:2,schedulingPolicy:process.env.NODE_CLUSTER_SCHED_POLICY==="none"?1:2,
  setupPrimary,setupMaster:setupPrimary,fork,disconnect,
});
if(childId>0) {
  const worker=new ClusterWorker({id:childId,state:"online",process:process as unknown as Channel});
  for(const key of ["workers","SCHED_NONE","SCHED_RR","schedulingPolicy","setupPrimary","setupMaster","fork","disconnect"]) {
    Reflect.deleteProperty(cluster,key);
  }
  Object.assign(cluster,{worker});
  process.on("disconnect",()=>{
    worker.state="disconnected";
    worker.emit("disconnect");
  });
}
