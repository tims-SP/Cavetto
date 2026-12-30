// Spec: docs/specs/node-compat.md
import { Duplex } from "node:stream";
import { Buffer } from "node:buffer";
import { rpc } from "./bridge.cjs";

const MAX_BUFFERED = 256 * 1024;
const CHUNK_SIZE = 32 * 1024;

// Extra stdio slots are logical, per-launch byte streams. They never
// select a host descriptor by its numeric value.
const pipes = new Map<number, Map<number, Duplex>>();
export function openPipe(launchId:number,fd:number):Duplex {
  if(!Number.isInteger(fd)||fd<4||fd>15) throw new RangeError("Invalid cluster pipe");
  let channels=pipes.get(launchId);
  if(!channels) pipes.set(launchId,channels=new Map());
  const existing=channels.get(fd);
  if(existing) return existing;
  const send=(payload:string|null)=>rpc("cluster_send",launchId,["pipe",fd,payload]);
  const stream=new Duplex({
    highWaterMark:MAX_BUFFERED,
    read(){},
    write(chunk:Buffer,_encoding,callback){
      if(pipes.get(launchId)?.get(fd)!==stream){callback(new Error("Cluster pipe closed"));return;}
      try {
        for(let offset=0;offset<chunk.length;offset+=CHUNK_SIZE){
          send(chunk.subarray(offset,offset+CHUNK_SIZE).toString("base64"));
        }
      } catch(error){callback(error as Error);return;}
      callback();
    },
    final(callback){
      try{if(pipes.get(launchId)?.get(fd)===stream)send(null);}
      catch(error){callback(error as Error);return;}
      callback();
    }
  });
  channels.set(fd,stream);
  return Object.assign(stream,{ref(){return this},unref(){return this}});
}
export function deliverPipe(launchId:number,fd:number,data:string|null){
  const stream=pipes.get(launchId)?.get(fd);
  if(!stream || stream.destroyed)return;
  const chunk=data===null?null:Buffer.from(data,"base64");
  if(chunk && stream.readableLength+chunk.length>MAX_BUFFERED){
    stream.destroy(Object.assign(new Error("IPC pipe full"),{code:"ENOBUFS"}));
  }else stream.push(chunk);
}
export function closePipes(launchId:number){
  const streams=pipes.get(launchId);
  pipes.delete(launchId);
  if(streams)for(const stream of streams.values()){
    if(stream.destroyed)continue;
    if(!stream.writableEnded)stream.end();
    stream.push(null);
  }
}
