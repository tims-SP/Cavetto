// Spec: docs/specs/node-compat.md
import {openPipe,deliverPipe,closePipes} from "./cluster-pipe.ts";
import { EventEmitter } from "node:events";
import { rpc, clusterEvents, servers } from "./bridge.cjs";

type Packet = unknown[];
type MessageCallback = (error: Error | null) => void;
type ClusterTarget = EventEmitter & {
  connected: boolean;
  send(message: unknown, ...rest: unknown[]): boolean;
  disconnect(): void;
};

const channelClosedError = () =>
  Object.assign(new Error("IPC channel is closed"), { code: "ERR_IPC_CHANNEL_CLOSED" });

const invalidTypeError = () =>
  Object.assign(new TypeError("The message argument must be a string, number, boolean, null, or an object without circular references"), { code: "ERR_INVALID_ARG_TYPE" });

const launchIds=new WeakMap<EventEmitter,number>();
export function spawnCluster(id:number,file:string,args:string[],env:NodeJS.ProcessEnv,silent:boolean,stdio?:string[]) {
  const {ChildProcess}=require("./child-process.ts") as typeof import("./child-process.ts");
  const child=new ChildProcess(process.execPath,[file,...args],{env,stdio:"pipe"},undefined,id);
  if(!silent && !stdio){
    child.stdout?.pipe(process.stdout,{end:false});
    child.stderr?.pipe(process.stderr,{end:false});
    child.stdout=null;
    child.stderr=null;
    child.stdio=[null,null,null];
  }
  const launch=launchIds.get(child);
  if(launch!==undefined && stdio && child.stdio){
    for(let fd=3;fd<stdio.length;fd++){
      child.stdio[fd]=stdio[fd]==="pipe"?openPipe(launch,fd):null;
    }
  }
  return child;
}

// A Worker disconnect drains listeners. Disconnecting the underlying
// ChildProcess instead terminates a worker that has no voluntary exit.
const graceful=new WeakMap<EventEmitter,()=>void>();
export function disconnectWorker(child:EventEmitter & {disconnect():void}){
  const request=graceful.get(child);
  if(request) request();
  else child.disconnect();
}
export function notifyListening(address:{family:string,address:string,port:number}){
  if(clusterEvents.has(0) && process.connected){
    rpc("cluster_send",0,["listening",{addressType:address.family==="IPv6"?6:4,address:address.address,port:address.port}]);
  }
}

export function installClusterChild(): number {
  const id: unknown = rpc("cluster_id");
  if(id===-1){
    // A spawned primary has an upstream process channel but no worker id.
    // Only message/disconnect listeners should keep that channel referenced.
    attachCluster(process,0);
    const watched=(name:string|symbol)=>name==="message" || name==="disconnect";
    process.on("newListener",name=>{if(watched(name)) rpc("primary_ref",true);});
    process.on("removeListener",name=>{
      if(watched(name) && !process.listenerCount("message") && !process.listenerCount("disconnect")){
        rpc("primary_ref",false);
      }
    });
    return 0;
  }
  if (typeof id !== "number" || id <= 0) return 0;
  attachCluster(process as unknown as ClusterTarget, 0);
  rpc("cluster_send", 0, ["online"]);
  return id;
}

export function attachCluster(emitter: EventEmitter, launchId: number): void {
  launchIds.set(emitter,launchId);
  const target = emitter as ClusterTarget;
  let connected = true;
  let disconnectEmitted = false;
  let voluntary = false;

  const emitDisconnect = (): void => {
    connected = false;
    if (disconnectEmitted) return;
    disconnectEmitted = true;
    clusterEvents.delete(launchId);
    closePipes(launchId);
    target.connected = false;
    target.emit("disconnect");
  };

  target.connected = true;

  clusterEvents.set(launchId, (packet: unknown[]) => {
    if (!Array.isArray(packet) || packet.length === 0) return;
    const [type, ...args] = packet;
    if(type==="pipe"){
      const [fd,data]=args;
      if(typeof fd==="number" && (typeof data==="string"||data===null)) deliverPipe(launchId,fd,data);
      return;
    }
    if (type === "message") {
      target.emit("message", args[0], undefined);
      return;
    }
    if (type === "listening" && launchId !== 0) {
      target.emit("listening", args[0]);
      return;
    }
    if (type === "disconnect" || type === "forced") {
      if(launchId!==0 && type==="disconnect") target.emit("voluntaryDisconnect");
      const done = () => {
        rpc("cluster_close", launchId);
        if(launchId===0 && type==="forced") process.exit(0);
        else emitDisconnect();
      };
      if(launchId===0 && type==="disconnect"){
        voluntary=true;
        const active=Array.from(servers.values()).filter(server=>server.listening);
        let pending=active.length;
        if(pending){
          for(const server of active) server.close(()=>{if(!--pending) done()});
          return;
        }
      }
      done();
      return;
    }
    if (type === "online") {
      target.emit("online");
      return;
    }
    if (type === "closed") {
      if(launchId===0 && !voluntary) process.exit(0);
      else emitDisconnect();
      return;
    }
  });

  target.send = (message: unknown, ...rest: unknown[]): boolean => {
    if (message === undefined) throw Object.assign(new TypeError("The message argument must be specified"), {code:"ERR_MISSING_ARGS"});
    if (!["string","number","boolean","object"].includes(typeof message)) throw invalidTypeError();
    const last = rest.at(-1);
    const callback = typeof last === "function" ? last as MessageCallback : undefined;
    const fail = (error: Error) => {
      if (callback) process.nextTick(callback, error);
      else process.nextTick(() => target.emit("error", error));
      return false;
    };
    if (!connected) return fail(channelClosedError());
    const packet = JSON.parse(JSON.stringify(["message", message])) as Packet;
    try {
      rpc("cluster_send", launchId, packet);
    } catch (error) {
      return fail(error instanceof Error ? error : channelClosedError());
    }
    if (callback) process.nextTick(callback, null);
    return true;
  };

  const disconnect = (kind:string): void => {
    if (!connected) return;
    // A full IPC socket rejects the packet. Leave the channel connected so
    // the caller can retry, and do not mistake a later close for a request.
    rpc("cluster_send", launchId, [kind]);
    connected = false;
    target.connected = false;
  };
  graceful.set(target,()=>{disconnect("disconnect");voluntary=true;});
  target.disconnect=()=>{
    if(!connected){
      target.emit("error",Object.assign(new Error("IPC channel is already disconnected"),{code:"ERR_IPC_DISCONNECTED"}));
      return;
    }
    disconnect(launchId===0?"disconnect":"forced");
  };
}
