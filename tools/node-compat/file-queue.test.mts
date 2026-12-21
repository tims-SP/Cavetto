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

test("preparing data keeps a write ahead of close without consuming a native slot", async () => {
  const {queue, started, submit, rejected} = fixture();
  const write = queue.prepareWrite({
    id: 1, fd: 7, op: "fs.fd.writeFile", header: "",
    start: () => started.push(1),
    reject: () => rejected.push(1),
  }, async () => new Uint8Array([42]));
  submit(2, 7, "close");
  for (let id = 3; id <= 10; id++) submit(id, 8, "read");
  assert.deepEqual(started, [3, 4, 5, 6, 7, 8, 9, 10]);
  await write;
  assert.equal(queue.pending, 2);
  queue.complete(3);
  assert.deepEqual(started.slice(8), [1]);
  queue.complete(4);
  assert.equal(queue.pending, 1);
  queue.complete(1);
  assert.deepEqual(started.slice(8), [1, 2]);
  assert.equal(queue.pending, 0);
  assert.deepEqual(rejected, []);
});

test("a queued write that fails to start releases the waiting flush", async () => {
  const {queue, started, submit, rejected} = fixture();
  for (let id = 1; id <= 8; id++) submit(id, 8, "read");
  const write = queue.prepareWrite({
    id: 9, fd: 7, op: "fs.fd.writeFile", header: "",
    start() { throw new Error("Failed to start"); },
    reject: () => rejected.push(9),
  }, async () => new Uint8Array([42]));
  submit(10, 7, "sync");
  await write;
  queue.complete(1);
  assert.deepEqual(rejected, [9]);
  assert.deepEqual(started.slice(8), [10]);
  assert.equal(queue.pending, 0);
});

test("preparation is bounded and a rejected input releases its reservation", async () => {
  const {queue, started, submit} = fixture();
  function prepare(id: number) {
    return queue.prepareWrite({
      id, fd: 7, op: "fs.fd.writeFile", header: "",
      start: () => assert.fail("invalid input reached native code"),
      reject: () => assert.fail("invalid input reached the native queue"),
    }, async () => { throw new Error("input failed"); });
  }
  const writes = Array.from({length: 256}, (_, index) => assert.rejects(prepare(index), /input failed/));
  assert.equal(queue.pending, 256);
  const overflow = assert.rejects(prepare(256), {code: "ENOBUFS"});
  await Promise.all([...writes, overflow]);
  assert.equal(queue.pending, 0);
  submit(257, 7, "close");
  assert.deepEqual(started, [257]);
});
