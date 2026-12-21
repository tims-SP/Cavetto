// Spec: docs/specs/node-compat.md
"use strict";
const {Worker}=require("node:worker_threads");
const {DatabaseSync}=require("node:sqlite");
const assert=require("node:assert/strict");
const db=new DatabaseSync(":memory:");
db.exec("CREATE TABLE data (v BLOB); INSERT INTO data VALUES (X'AA')");
function query(workerData) {
  const worker=new Worker(`
    const {parentPort,workerData}=require("node:worker_threads");
    const {DatabaseSync}=require("node:sqlite");
    if(process.getBuiltinModule("node:sqlite").DatabaseSync!==DatabaseSync||
       process.getBuiltinModule("sqlite")!==undefined)throw Error("SQLite module identity");
    const db=new DatabaseSync(":memory:");
    db.exec("CREATE TABLE data (v BLOB)");
    db.prepare("INSERT INTO data VALUES (?)").run(Uint8Array.of(0,workerData,255));
    const copy=new DatabaseSync(":memory:");
    copy.deserialize(db.serialize());
    db.close();
    copy.function("echo",value=>value);
    const row=copy.prepare("SELECT echo(v) AS v FROM data").get();
    parentPort.postMessage(Array.from(row.v));
    copy.close();
  `,{eval:true,workerData});
  return new Promise((resolve,reject)=>{
    const messages=[];
    worker.on("message",value=>messages.push(value));
    worker.on("error",reject);
    worker.on("exit",code=>resolve({code,messages}));
  });
}
Promise.all([query(1),query(2)]).then(rows=>{
  assert.deepEqual(rows,[{code:0,messages:[[0,1,255]]},{code:0,messages:[[0,2,255]]}]);
  assert.deepEqual(Array.from(db.prepare("SELECT v FROM data").get().v),[170]);
  db.close();
  const line=JSON.stringify({status:"PASS",rows});
  if(typeof cavettoEmit==="function")cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",line],["insert",1,2,null]]));
  else console.log("result="+line);
});
