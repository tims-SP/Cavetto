// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {test} from "node:test";
import {FileQueue} from "./file-queue.ts";

function fixture(){
  const queue=new FileQueue();
  const started:number[]=[];
  const rejected:number[]=[];
  function submit(id:number,fd:number,op:string,fail=false){
    queue.submit({id,fd,op:"fs.fd."+op,header:"",bytes:new Uint8Array(),
      start(){
        if(fail)throw new Error("Failed to start");
        started.push(id);
      },
      reject(){rejected.push(id)}
    });
  }
  return {queue,started,rejected,submit};
}

for(const op of ["sync","datasync","close"]){
  test(op+" waits only for earlier writes on the same descriptor",()=>{
    const {queue,started,submit}=fixture();
    submit(1,7,"write");
    submit(2,7,"writeFile");
    submit(3,7,op);
    submit(4,8,op);
    submit(5,7,"write");
    assert.deepEqual(started,[1,2,4,5]);
    queue.complete(2);
    assert.equal(queue.pending,1);
    queue.complete(1);
    assert.deepEqual(started,[1,2,4,5,3]);
    assert.equal(queue.pending,0);
  });
}

test("a queued write blocks a flush until completion, even under load",()=>{
  const {queue,started,submit,rejected}=fixture();
  for(let i=1;i<=8;i++)submit(i,8,"read");
  submit(9,7,"write");
  submit(10,7,"sync");
  submit(11,8,"write",true);
  submit(12,8,"sync");
  queue.complete(1);
  queue.complete(2);
  assert.deepEqual(rejected,[11]);
  assert.deepEqual(started.slice(8),[9,12]);
  queue.complete(9);
  assert.deepEqual(started.slice(8),[9,12,10]);
  assert.equal(queue.pending,0);
});
