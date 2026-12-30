// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-sockets-"));
const probe = join(dir,"sockets.cjs");
const script = String.raw`{
  const report = value => {
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  const net = process.getBuiltinModule("net");
  const dgram = process.getBuiltinModule("dgram");
  const tty = process.getBuiltinModule("tty");
  const stream = tty.WriteStream.prototype;
  const colors = [{},{TERM:"xterm-256color"},{TERM:"dumb"},{TERM:"screen"},{COLORTERM:"truecolor"},
    {FORCE_COLOR:"3"},{NO_COLOR:"1",TERM:"xterm"},{CI:"1",GITHUB_ACTIONS:"true"},
    {CI:"1",CI_NAME:"codeship"},{CI:"1",CIRCLECI:""},{CI:"1",DRONE:"",GITHUB_ACTIONS:"1"},
    {CI:"1",TF_BUILD:"1",AGENT_NAME:"runner"},{TEAMCITY_VERSION:"9.1.1"},
    {TEAMCITY_VERSION:"9.0.1"},{NO_COLOR:"",TERM:"xterm-256color"},
    {FORCE_COLOR:"2",get TERM(){throw Error("forced color read TERM");}},
    {NODE_DISABLE_COLORS:"1",get TERM(){throw Error("disabled color read TERM");}}].map(
      env=>[stream.getColorDepth(env),stream.hasColors(env),stream.hasColors(256,env)]);
  const invalidEnv = (() => {
    try { return stream.hasColors(16, null); } catch (error) { return error.name; }
  })();
  const writes = [];
  const {Console}=process.getBuiltinModule("console");
  const {Writable}=process.getBuiltinModule("stream");
  const sink=new Writable({write(data,encoding,done){writes.push(String(data));done();}});
  sink.isTTY=true;
  for(const construct of [
    ()=>new Console(sink,null),
    ()=>new Console({stdout:sink,stderr:null}),
    ()=>new Console({stdout:sink,inspectOptions:[]}),
    ()=>new Console({stdout:sink,colorMode:"auto",inspectOptions:new Map([[sink,{colors:false}]])}),
  ]){
    try{construct();writes.push("accepted");}catch(error){writes.push(error.code);}
  }
  const logger=new Console(sink);
  sink.getColorDepth=()=>{throw Error("plain string requested color depth");};
  logger.log("plain");
  const sample={[Symbol.for("nodejs.util.inspect.custom")](depth,options){return String(options.colors);}};
  sink.getColorDepth=()=>1;
  logger.log(sample);
  sink.getColorDepth=()=>8;
  logger.log(sample);
  let probes=0;
  sink.getColorDepth=()=>{probes++;return 1;};
  new Console({stdout:sink,inspectOptions:{colors:true}}).log(sample);
  writes.push("probes="+probes);
  const output = {columns:80,rows:24,write(data) {writes.push(data);return true;}};
  stream.cursorTo.call(output,2,4);
  stream.moveCursor.call(output,3,-1);
  stream.clearLine.call(output,-1);
  stream.clearScreenDown.call(output);
  const terminal = [tty.isatty(-1),Object.getPrototypeOf(tty.ReadStream)===net.Socket,
    Object.getPrototypeOf(tty.WriteStream)===net.Socket,stream.isTTY,stream.getWindowSize.call(output),writes,colors,invalidEnv];

  const props = ["localAddress","localFamily","localPort","remoteAddress","remoteFamily","remotePort",
    "pending","bytesRead","bytesWritten","bufferSize","readyState"];
  const descriptors = props.map(k=>{
    const desc = Object.getOwnPropertyDescriptor(net.Socket.prototype,k);
    return [k,typeof desc.get,typeof desc.set,desc.enumerable,desc.configurable];
  });
  function tcp() {
    return new Promise((resolve,reject)=>{
      const phases = {};
      const sample = (key,s)=> {
        phases[key] = props.map(k=>k.endsWith("Port") ? (s[k] === undefined ? null : s[k] > 0) : s[k]);
      };
      let peerPort;
      let clientPort;
      const client = new net.Socket();
      sample("new",client);
      const server = net.createServer(peer=>{
        peer.on("error",reject);
        sample("accepted",peer);
        peerPort=peer.remotePort;
        peer.on("data",data=>peer.end(data));
      });
      server.on("error",reject);
      server.listen(0,"127.0.0.1",()=>{
        const {port} = server.address();
        client.on("error",reject);
        client.on("data",()=>sample("read",client));
        client.on("end",()=>sample("end",client));
        client.on("finish",()=>sample("finish",client));
        client.on("close",hadError=>{
          sample("closed",client);
          server.close(()=>resolve({phases,hadError,listening:server.listening,
            ports:[clientPort===peerPort,client.remotePort===port]}));
        });
        client.connect(port,"127.0.0.1",()=>{
          sample("connected",client);
          clientPort=client.address().port;
          client.write("abc");
          sample("write",client);
        });
        sample("pending",client);
      });
    });
  }
  function udp() {
    return new Promise((resolve,reject)=>{
      const order = [];
      const u = dgram.createSocket("udp4");
      u.on("error",reject);
      u.on("listening",()=>order.push("listening"));
      u.on("connect",()=>order.push("connect"));
      const bound = u.bindSync({address:"127.0.0.1",port:0});
      u.setRecvBufferSize(10000);
      u.setSendBufferSize(15000);
      const sizes = [u.getRecvBufferSize(),u.getSendBufferSize()];
      const options = [u.setTTL(16),u.setMulticastTTL(4),u.setMulticastLoopback(1)];
      options.push(u.unref()===u,u.ref()===u,u.setMulticastInterface(bound.address));
      u.addMembership("239.255.0.25",bound.address);
      u.dropMembership("239.255.0.25",bound.address);
      u.addSourceSpecificMembership(bound.address,"232.0.0.25",bound.address);
      u.dropSourceSpecificMembership(bound.address,"232.0.0.25",bound.address);
      u.connectSync(bound.port,bound.address);
      const samePort = u.remoteAddress().port === u.address().port;
      process.nextTick(()=>order.push("tick"));
      Promise.resolve().then(()=>order.push("promise"));
      setImmediate(()=>u.close(()=>resolve({order,sizes,options,samePort})));
    });
  }
  // Adapter unit check. Inject terminal events independently of the loopback traffic.
  async function checkHostErrors() {
    if (typeof cavettoEmit !== "function") return;
    for (const expected of ["ETIMEDOUT", "EIO", "EACCES", "ECONNRESET"]) {
      const socket = new net.Socket();
      const codes = [];
      const closed = new Promise(resolve => socket.once("close", resolve));
      socket.once("error", error => codes.push(error.code));
      socket._writes.set(1, error => codes.push(error.code));
      socket.hostClosed(expected + ": socket shutdown");
      await closed;
      if (codes.length !== 2 || codes.some(code => code !== expected)) {
        throw Error("Wrong socket shutdown classification for " + expected + ": " + codes);
      }
    }
  }
  Promise.all([udp(),tcp(),checkHostErrors()]).then(([udp,tcp])=>report({status:"PASS",terminal,descriptors,tcp,udp}),
    error=>report({status:"FAIL",message:String(error),stack:error.stack}));
}`;
type Packet = {status:string,tcp:{phases:Record<string,unknown[]>},udp:{order:string[]}};
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, BENCH_DENY:"1", BENCH_OFFICIAL_LISTEN:"1", BENCH_UDP_LOCAL:"1"}});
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
  console.log(JSON.stringify({status:actual.status,tcp:Object.keys(actual.tcp.phases),udp:actual.udp.order}));
} finally { rmSync(dir,{recursive:true,force:true}); }
