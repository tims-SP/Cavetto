// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-events-"));
const probe = join(dir,"events.cjs");
const script = String.raw`{
  const {MessageChannel,receiveMessageOnPort} = process.getBuiltinModule("worker_threads");
  const report = value => {
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  const {transferableAbortSignal:mark,transferableAbortController:create} = process.getBuiltinModule("util");
  const code = fn=>{try { fn(); return null; } catch (e) { return [e.name,e.code]; }};
  (async()=>{
    const {AsyncLocalStorage} = process.getBuiltinModule("async_hooks");
    const {EventEmitterAsyncResource} = process.getBuiltinModule("events");
    const {SocketAddress,BlockList} = process.getBuiltinModule("net");

    const descriptors = [[AsyncLocalStorage,"name"],[EventEmitterAsyncResource,"asyncResource"],
      [SocketAddress,"port"],[BlockList,"size"]].map(([type,key])=>{
      const desc = Object.getOwnPropertyDescriptor(type.prototype,key);
      return [key,typeof desc.get,desc.enumerable,desc.configurable,desc.writable];
    });
    const context = new AsyncLocalStorage({name:123,defaultValue:"default"});
    const stores = [context.name,context.getStore()];
    const resource = context.run("outer",()=>new EventEmitterAsyncResource("test"));
    resource.on("read",()=>stores.push(context.getStore()));
    await context.run("nested",async()=>{
      await Promise.resolve();
      stores.push(context.getStore());
      resource.emit("read");
      stores.push(context.getStore());
    });
    resource.emitDestroy();
    stores.push(context.getStore());
    const addresses = ["127.1:80","256","0xffffffff","[1:0::]","[1::8]:123","host.invalid","::1"].map(s=>SocketAddress.parse(s));
    const sock = new SocketAddress({family:"ipv6",address:"2001:db8::a",flowlabel:88,port:66});
    const cloned = structuredClone(sock);
    const list = new BlockList();
    list.addCIDRs(["10.0.0.1/8","fe80::/10","::ffff:192.168.1.0/120"]);
    list.addRange("::1","::5","ipv6");
    list.addAddresses(["127.0.0.1",sock,"127.0.0.1"]);
    const shared = structuredClone(list);
    shared.removeAddress(sock);
    const rules = list.toJSON().sort();
    const restored = new BlockList();
    restored.fromJSON(JSON.stringify(list));
    const matches = ["::1","::6","127.0.0.1","192.168.1.5","10.0.0.0","::ffff:10.0.0.1","fe80::4","2001:db8::a"].map(
      address=>restored.check(address,address.includes(":")?"ipv6":"ipv4"));
    const invalid = [code(()=>list.addAddresses(["8.8.8.8","bad"])),code(()=>list.addCIDRs(["::/96","bad"])),
      code(()=>list.addCIDR("10.0.0.0/08")),code(()=>list.addSubnet("127.0.0.1",33))];
    const beforeClear = list.size;
    shared.clear();
    const checks = {descriptors,stores,addresses,cloned,branded:SocketAddress.isSocketAddress(cloned),
      rules,roundtrip:restored.rules.sort(),matches,invalid,beforeClear,cleared:list.size};
    const controller = new AbortController();
    const signal = mark(controller.signal);
    const errors = [code(()=>mark(12)),code(()=>structuredClone(signal)),
      code(()=>structuredClone(signal,{transfer:[signal,signal]})),
      code(()=>structuredClone({signal})),code(()=>structuredClone(null,{transfer:[new AbortController().signal]}))];
    const packet = {signal,alias:signal,links:new Map([[signal,new Set([signal])]])};
    packet.self = packet;
    const copy = structuredClone(packet,{transfer:[signal]});
    const {port1,port2} = new MessageChannel();
    port1.postMessage(signal,{transfer:[signal]});
    const other = receiveMessageOnPort(port2).message;
    port1.close();
    port2.close();
    const order = [];
    const wait = s=>new Promise(resolve=>s.addEventListener("abort",()=>resolve(s.reason),{once:true}));
    const done = Promise.all([wait(copy.signal),wait(other)]);
    signal.onabort = ()=>order.push("source");
    controller.abort({message:"boom"});
    order.push(copy.signal.aborted);
    await Promise.resolve();
    order.push(other.aborted);
    const hold = setTimeout(()=>report({status:"FAIL",error:"missing signal"}),2500);
    const [a,b] = await done;
    clearTimeout(hold);
    const immediate = structuredClone(signal,{transfer:[signal]});
    const c = create();
    c.abort();
    const reason = structuredClone(c.signal,{transfer:[c.signal]}).reason;
    const events = [];
    process.on("uncaughtExceptionMonitor",(e,origin)=>events.push(["monitor",e.message,origin]));
    process.on("uncaughtException",(e,origin)=>events.push(["event",e.message,origin]));
    process.setUncaughtExceptionCaptureCallback(e=>{
      events.push(["captured",e.message,process.hasUncaughtExceptionCaptureCallback()]);
      process.setUncaughtExceptionCaptureCallback(null);
    });
    process.nextTick(()=>{ throw new Error("tick"); });
    setImmediate(()=>{ throw new Error("immediate"); });
    setImmediate(()=>setImmediate(()=>{
      const {Domain} = process.getBuiltinModule("domain");
      const members = Object.getOwnPropertyDescriptor(Domain.prototype,"members");
      const domain = [members.writable,members.enumerable,members.configurable,new Domain().members.length];
      report({status:"PASS",checks,domain,errors,order,events,
      state:process.hasUncaughtExceptionCaptureCallback(),identities:[signal===controller.signal,
      copy.self===copy,copy.signal===copy.alias,copy.links.get(copy.signal).has(copy.signal),other instanceof AbortSignal],
      reasons:[a,b,a===b,a===signal.reason,immediate.aborted,immediate.reason===signal.reason,reason.name,reason.code]});
    }));
  })().catch(e=>report({status:"FAIL",error:String(e),stack:e.stack}));
}`;
type Packet = {status:string,events:unknown[]};
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, BENCH_DENY:"1", BENCH_APP_FILES:"1"}});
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
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:actual.status,events:actual.events}));
} finally { rmSync(dir,{recursive:true,force:true}); }
