// Spec: docs/specs/node-compat.md
// Each realm supplies its own private control function and event map.
function result(r){if(r.error){const e=new Error(r.error);e.code=/^([A-Z0-9_]+):/.exec(r.error)?.[1]||'EIO';throw e;}return r.ok}

function createWorkerBridge(control){
  const rpc=(op,...args)=>result(control(JSON.stringify([op,args])));
  const workerEvents = new Map();
  // A suspended poll already owns these frames. Index the original slots
  // in FIFO order, without copying payloads or touching a later native slot.
  const pending = new Map();
  const get = pending.get.bind(pending), set = pending.set.bind(pending), drop = pending.delete.bind(pending);
  const FrameSet = Set, isArray = Array.isArray, apply = Reflect.apply;
  const {add,delete:remove,values} = FrameSet.prototype;
  const size = Object.getOwnPropertyDescriptor(FrameSet.prototype,'size').get;
  const next = Object.getPrototypeOf(new FrameSet().values()).next;
  function takeFrame(id,frame){
    const queue=get(id);
    if(!queue||!apply(remove,queue,[frame]))return false;
    if(!apply(size,queue,[]))drop(id);
    return true;
  }
  function stageWorkers(events){
   // Materialize native clones before callbacks or timer yields can start
   // another poll. This includes final messages batched with worker exit.
   for(let i=0;i<events.length;i++){
     const event=events[i];
     if(event[0]!=='worker')continue;
     const id=event[1],frame=event[2];
     let queue=get(id);
     if(!queue)set(id,queue=new FrameSet());
     apply(add,queue,[frame]);
     const port=frame[0]==='port_clone';
     if(!port&&frame[0]!=='clone')continue;
     try{
       frame[1]=control('["worker_take_clone",[]]',id,frame[1]);
       // Leave JSON message frames (including loader replies) untouched.
       frame[0]=port?'port':'ordinary';
     }catch(error){
       frame[0]='messageerror';
       frame[1]=error;
     }
   }
  }
  function emitWorker(id,value){
     // A synchronous receive may already have consumed this exact slot.
     if(!takeFrame(id,value))return;
     // A later timer may suspend the batch. Release the pump's reference to
     // the delivered graph immediately, even when the listener throws.
     try{workerEvents.get(id)?.(value[0],value[1])}finally{value[1]=undefined}
  }
  function workerPacket(request,value,transfer){
   const response=transfer?.length ? control(request,value,undefined,...transfer) : control(request,value);
   if(response===-2) throw Object.assign(new Error("Worker clone packet exceeds its byte budget"),{code:"ENOBUFS"});
   if(response===false) throw new (require("./dom-exception.ts").DomError)("Invalid Worker transfer list","DataCloneError");
   return result(response);
  }
  function receiveWorkerPort(id,port){
   const queue=get(id);
   if(!queue)return control('["worker_receive_port",[]]',id,port);
   const frame=apply(next,apply(values,queue,[]),[]).value;
   if(frame[0]!=='port')return;
   const packet=frame[1];
   // Three-item offers belong to Worker itself. Their first ticket is
   // not a destination, even when the rest of the batch contains one.
   if(!isArray(packet)||(packet.length!==2&&packet.length!==4)||packet[0]!==port)return;
   if(!takeFrame(id,frame))return;
   frame[1]=undefined;
   return packet;
  }
  /** @param {ArrayBuffer[]} [transfer]
   *  @param {number} [route] */
  function postWorkerMessage(id,value,transfer,route){
   return workerPacket(JSON.stringify(["worker_post_clone",route===undefined?[id]:[id,route]]),value,transfer);
  }
  /** @param {ArrayBuffer[]} [transfer] */
  function startWorker(id,filename,input,ids,buffers,shareEnv,transfer){
   return workerPacket(JSON.stringify(['worker_start',[id,filename,input,ids,shareEnv]]),buffers,transfer);
  }
  return {rpc,workerEvents,startWorker,postWorkerMessage,receiveWorkerPort,stageWorkers,emitWorker};
}
module.exports={result,createWorkerBridge};
