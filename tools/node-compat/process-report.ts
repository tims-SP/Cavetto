// Spec: docs/specs/node-compat.md
// Reports are snapshots of this application. Do not walk the host environment,
// expose native handles, or invent engine heap, native stack or libuv data.
import type {Socket} from "node:net";
import {received} from "./argument-errors.ts";
import {rpc, servers, sockets} from "./bridge.cjs";

function checkType(name:string, expected:string, value:unknown):never {
  throw Object.assign(new TypeError(
    `The "${name}" argument must be of type ${expected}. Received ${received(value)}`),
    {code:"ERR_INVALID_ARG_TYPE"});
}

function javascriptStack(err:unknown) {
  if (err === undefined) {
    const stack = new Error().stack?.split("\n").slice(1) ?? [];
    return {message:"Error [ERR_SYNTHETIC]: JavaScript Callstack",stack,errorProperties:{code:"ERR_SYNTHETIC"}};
  }
  if (!err || typeof err !== "object" || Array.isArray(err)) checkType("err","object",err);
  const raw = "stack" in err && typeof err.stack === "string" ? err.stack : "";
  if (!raw) return {message:"No stack.",stack:["Unavailable."],errorProperties:{}};
  const lines = raw.split("\n");
  // SpiderMonkey uses function@location without a leading Error: line.
  const message = err instanceof Error && lines[0]?.includes("@") ? String(err) : lines.shift();
  const properties = Object.keys(err).filter(key=>!["message","stack"].includes(key));
  const errorProperties = Object.fromEntries(properties.map(key=>[key,String(Reflect.get(err,key))]));
  return {message,...(lines.length ? {stack:lines.map(s=>s.trim())} : {}),errorProperties};
}

function endpoint(ip?:string,port?:number) {
  return ip ? {ip,port} : null;
}

function handles() {
  const list:Record<string,unknown>[] = [];
  for (const server of servers.values()) {
    if (!server.listening) continue;
    const addr = server.address();
    list.push({type:typeof addr==="string" ? "pipe" : "tcp",is_active:true,
      localEndpoint:typeof addr==="string" ? addr : endpoint(addr?.address,addr?.port),
      remoteEndpoint:null,writeQueueSize:0});
  }
  for (const socket of sockets.values() as Iterable<Socket & {path?:string}>) {
    if (socket.destroyed) continue;
    list.push({type:socket.path ? "pipe" : "tcp", is_active:true,
      localEndpoint:socket.path ?? endpoint(socket.localAddress,socket.localPort),
      remoteEndpoint:endpoint(socket.remoteAddress,socket.remotePort),
      writeQueueSize:socket.writableLength,readable:socket.readable,writable:socket.writable});
  }
  for (const name of process.getActiveResourcesInfo()) {
    if (name==="Timeout" || name==="Immediate") {
      list.push({type:name==="Timeout"?"timer":"check",is_active:true,is_referenced:true});
    }
  }
  return list;
}

function usage(stats:NodeJS.ResourceUsage) {
  const userCpuSeconds = stats.userCPUTime / 1e6;
  const kernelCpuSeconds = stats.systemCPUTime / 1e6;
  const scale = 100 / Math.max(process.uptime(),0.001);
  return {userCpuSeconds,kernelCpuSeconds,cpuConsumptionPercent:(userCpuSeconds+kernelCpuSeconds)*scale,
    userCpuConsumptionPercent:userCpuSeconds*scale,kernelCpuConsumptionPercent:kernelCpuSeconds*scale,
    fsActivity:{reads:stats.fsRead,writes:stats.fsWrite}};
}

const defaults = {
  directory:"",filename:"",compact:false,excludeNetwork:false,signal:"SIGUSR2",
  reportOnFatalError:false,reportOnSignal:false,reportOnUncaughtException:false,excludeEnv:false,
};
let sequence = 0;
const pad = (n:number) => String(n).padStart(2,"0");
function defaultName(now:Date,threadId:number) {
  const day = [now.getFullYear(),pad(now.getMonth()+1),pad(now.getDate())].join("");
  const time = [now.getHours(),now.getMinutes(),now.getSeconds()].map(pad).join("");
  return ["report",day,time,process.pid,threadId,String(++sequence).padStart(3,"0"),"json"].join(".");
}

export function createReport() {
  const config = {...defaults};
  function snapshot(err:unknown,filename:string|null,event:string,trigger:string) {
    const stack = javascriptStack(err);
    const os = process.getBuiltinModule("os")!;
    const time = new Date();
    const cpus = os.cpus().map(({model,speed,times})=>({model,speed,...times}));
    const header = {
      reportVersion:5,event,trigger,filename,dumpEventTime:time.toISOString().slice(0,19)+"Z",
      dumpEventTimeStamp:String(+time),processId:process.pid,
      threadId:process.getBuiltinModule("worker_threads")?.threadId,
      cwd:process.cwd(),commandLine:[...process.argv],nodejsVersion:process.version,
      wordSize:["ia32","arm","mips","mipsel","ppc","wasm32"].includes(process.arch)?32:64,
      arch:process.arch,platform:process.platform,componentVersions:{...process.versions},
      release:{...process.release},osName:os.type(),osRelease:os.release(),
      osVersion:os.version(),osMachine:os.machine(),cpus,host:os.hostname(),
      ...(config.excludeNetwork ? {} : {networkInterfaces:Object.entries(os.networkInterfaces())
        .flatMap(([name,rows])=>(rows ?? []).map(row=>({
          name,internal:row.internal,mac:row.mac,address:row.address,netmask:row.netmask,
          family:row.family,...(row.family==="IPv6" ? {scopeid:row.scopeid} : {}),
        })))}),
    };
    const stats = process.resourceUsage();
    const {rss,heapTotal,heapUsed} = process.memoryUsage();
    return {
      header,javascriptStack:stack,
      javascriptHeap:{totalMemory:heapTotal,usedMemory:heapUsed},
      resourceUsage:{free_memory:os.freemem(),total_memory:os.totalmem(),rss,
        constrained_memory:process.constrainedMemory(),available_memory:process.availableMemory(),
        ...usage(stats),maxRss:stats.maxRSS*1024,
        pageFaults:{IORequired:stats.majorPageFault,IONotRequired:stats.minorPageFault}},
      uvthreadResourceUsage:usage(rpc("resource_usage",true)),
      libuv:handles(),...(config.excludeEnv ? {} : {environmentVariables:{...process.env}}),
    };
  }

  function write(file:unknown,err:unknown,event:string,trigger:string) {
    if (file!==null && typeof file==="object") { err=file; file=undefined; }
    if (file!==undefined && typeof file!=="string") checkType("file","string",file);
    if (file?.includes("\0")) throw Object.assign(
      new TypeError("Report file path must not contain null bytes"),{code:"ERR_INVALID_ARG_VALUE"});
    const name = file || config.filename || defaultName(new Date(),process.getBuiltinModule("worker_threads")!.threadId);
    const report = snapshot(err,name,event,trigger);
    const data = JSON.stringify(report,null,config.compact ? 0 : 2)+"\n";
    if (name==="stdout" || name==="stderr") process[name].write(data);
    else {
      const path = config.directory ? process.getBuiltinModule("path")!.join(config.directory,name) : name;
      try { process.getBuiltinModule("fs")!.writeFileSync(path,data,{mode:0o600}); }
      catch (error) {
        if (!(error instanceof Error) || !("code" in error) ||
            !["ENOENT","EISDIR","ENOTDIR","EEXIST","ENOSPC","EROFS"].includes(String(error.code))) throw error;
        process.stderr.write("Failed to open Node.js report file: "+name+"\n");
        return "";
      }
    }
    return name;
  }
  function onSignal() { write(undefined,undefined,config.signal,"Signal"); }
  const api = {
    writeReport(file?:unknown,err?:unknown) { return write(file,err,"JavaScript API","API"); },
    getReport(err?:unknown) { return snapshot(err,null,"JavaScript API","GetReport"); },
  };
  for (const key of Object.keys(config) as (keyof typeof defaults)[]) {
    Object.defineProperty(api,key,{
      configurable:true,enumerable:true,get:()=>config[key],
      set(value:unknown) {
        if (typeof value!==typeof defaults[key]) {
          checkType(key.startsWith("reportOn")?"trigger":key,typeof defaults[key],value);
        }
        if (key==="signal" && typeof value==="string") {
          const signals = process.getBuiltinModule("os")!.constants.signals;
          if (!Object.hasOwn(signals,value)) {
            const hint = Object.hasOwn(signals,value.toUpperCase()) ? " (signals must use all capital letters)" : "";
            throw Object.assign(new TypeError("Unknown signal: "+value+hint),{code:"ERR_UNKNOWN_SIGNAL"});
          }
        }
        const update = key==="signal" || key==="reportOnSignal";
        if (update && config.reportOnSignal) process.removeListener(config.signal,onSignal);
        Reflect.set(config,key,value);
        if (update && config.reportOnSignal) process.on(config.signal,onSignal);
      },
    });
  }
  return {
    api,
    uncaught(error:unknown) {
      if (config.reportOnUncaughtException) {
        write(undefined,error instanceof Error ? error : new Error(String(error)),"Exception","Exception");
      }
    },
  };
}
