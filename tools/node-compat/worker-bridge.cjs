// Spec: docs/specs/node-compat.md
// Each realm supplies its own private control function and event map.
function result(r){if(r.error){const e=new Error(r.error);e.code=/^([A-Z0-9_]+):/.exec(r.error)?.[1]||'EIO';throw e;}return r.ok}

function createWorkerBridge(control){
  const rpc=(op,...args)=>result(control(JSON.stringify([op,args])));
  const workerEvents = new Map();
  // A suspended poll can already own older packets. A synchronous port read
  // may not leapfrog them, including when a timer yields mid-batch.
  const pendingWorkerFrames = new Map();
  function stageWorkers(events){
   // Materialize native clones before callbacks or timer yields can start
   // another poll. This includes final messages batched with worker exit.
   for(let i=0;i<events.length;i++){
     const event=events[i];
     if(event[0]!=='worker')continue;
     pendingWorkerFrames.set(event[1],(pendingWorkerFrames.get(event[1])||0)+1);
     const port=event[2][0]==='port_clone';
     if(!port&&event[2][0]!=='clone')continue;
     const id=event[1],frame=event[2];
     try{
       frame[1]=control('["worker_take_clone",[]]',id,frame[1]);
       frame[0]=port?'port':'message';
     }catch(error){
       frame[0]='messageerror';
       frame[1]=error;
     }
   }
  }
  function emitWorker(id,value){
     const left=pendingWorkerFrames.get(id)-1;
     if(left)pendingWorkerFrames.set(id,left);
     else pendingWorkerFrames.delete(id);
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
   if(!pendingWorkerFrames.has(id))return control('["worker_receive_port",[]]',id,port);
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
