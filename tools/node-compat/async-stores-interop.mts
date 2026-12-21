// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-als-"));
const probe = join(dir,"stores.cjs");
const script = String.raw`{
  const report = value => {
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
async function testStores() {
  const assert = process.getBuiltinModule('assert');
  const http = process.getBuiltinModule('http');
  const zlib = process.getBuiltinModule('zlib');
  const { AsyncLocalStorage } = process.getBuiltinModule('async_hooks');
  const results = [];

  // 1. AsyncLocalStorage isolation before and after await
  const als1 = new AsyncLocalStorage();
  const seen = [];
  await als1.run({ id: 'before-await' }, async () => {
    seen.push(als1.getStore()?.id ?? null);
    await Promise.resolve();
    seen.push(als1.getStore()?.id ?? null);
  });
  assert.deepStrictEqual(seen, ['before-await', 'before-await']);
  assert.strictEqual(als1.getStore(), undefined);

  // 2. Store cleanup after real HTTP client/server callback
  const als2 = new AsyncLocalStorage();
  let serverStore = undefined;
  let clientStore = undefined;
  const server = http.createServer((req, res) => {
    serverStore = als2.getStore();
    res.end('ok');
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  await als2.run({id:'http-store'},()=>new Promise((resolve, reject) => {
    const req = http.request({ host: '127.0.0.1', port, path: '/' }, (res) => {
      clientStore = als2.getStore();
      res.resume();
      res.on('end', resolve);
    });
    req.on('error', reject);
    req.end();
  }));
  await new Promise((resolve) => server.close(resolve));
  assert.strictEqual(serverStore, undefined);
  assert.strictEqual(clientStore?.id, 'http-store');
  // 3. zlib async completion with store
  const als3 = new AsyncLocalStorage();
  let zlibDone = false;
  let zlibStoreId = null;
  await als3.run({ id: 'zlib-store' }, () => new Promise((resolve, reject) => {
    const gz = zlib.createGzip();
    gz.end('hello world');
    gz.toArray().then((buf) => {
      zlibStoreId = als3.getStore()?.id ?? null;
      zlibDone = true;
      resolve(buf);
    }).catch(reject);
  }));
  assert.strictEqual(zlibDone, true);
  assert.strictEqual(zlibStoreId, 'zlib-store');
  assert.strictEqual(als3.getStore(), undefined);

  // 4. Absent/disabled checks
  const als4 = new AsyncLocalStorage();
  const outsideStore = als4.getStore();
  assert.strictEqual(outsideStore, undefined);
  const als5 = new AsyncLocalStorage();
  const disabledStore = await als5.run({ id: 'disabled' }, async () => {
    await Promise.resolve();
    return als5.getStore()?.id ?? null;
  });
  assert.strictEqual(disabledStore, 'disabled');
  assert.strictEqual(als5.getStore(), undefined);

  als5.disable();
  results.push(seen, [serverStore??null,clientStore?.id,als2.getStore()??null],
    [zlibDone,zlibStoreId], [outsideStore??null,disabledStore,als5.getStore()??null]);
  return results;
}
testStores().then(results=>report({status:"PASS",results}),
  err=>report({status:"FAIL",error:String(err),stack:err.stack}));
}`;
type Packet = {status:string,results:unknown[]};
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, BENCH_DENY:"1", BENCH_OFFICIAL_LISTEN:"1"}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(JSON.parse(output).payload) as Packet;
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return packet;
}
try {
  writeFileSync(probe,script);
  const ref = run(process.execPath,[probe]);
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.equal(ref.results.length,4);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify(actual));
} finally { rmSync(dir,{recursive:true,force:true}); }
