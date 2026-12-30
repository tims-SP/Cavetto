// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
import {rpc} from "./bridge.cjs";

function invalid(name: string, expected: string, value: unknown): never {
  const where = name.includes(".") ? "property" : "argument";
  throw Object.assign(new TypeError(`The "${name}" ${where} must be of type ${expected}. Received ${received(value)}`),
    {code:"ERR_INVALID_ARG_TYPE"});
}
function validMicros(value: unknown) {
  return typeof value === "number" && value >= 0 && value <= Number.MAX_SAFE_INTEGER;
}
function invalidMicros(name: string, value: unknown): never {
  throw Object.assign(new RangeError(`The property '${name}' is invalid. Received ${value}`),{code:"ERR_INVALID_ARG_VALUE"});
}
function cpu(thread: boolean, prevValue?: {user: number; system: number}) {
  if (prevValue) {
    if (!validMicros(prevValue.user)) {
      if (typeof prevValue !== "object" || Array.isArray(prevValue)) invalid("prevValue","object",prevValue);
      const user = prevValue.user;
      if (typeof user !== "number") invalid("prevValue.user","number",user);
      invalidMicros("prevValue.user",prevValue.user);
    }
    if (!validMicros(prevValue.system)) {
      const system = prevValue.system;
      if (typeof system !== "number") invalid("prevValue.system","number",system);
      invalidMicros("prevValue.system",prevValue.system);
    }
  }
  const usage = rpc("resource_usage",thread);
  if (prevValue) {
    return {user:usage.userCPUTime-prevValue.user,system:usage.systemCPUTime-prevValue.system};
  }
  return {user:usage.userCPUTime,system:usage.systemCPUTime};
}
function rss() {return rpc("process_rss");}

export const processMetrics = {
  cpuUsage:(prev?: NodeJS.CpuUsage) => cpu(false,prev),
  threadCpuUsage:(prev?: NodeJS.CpuUsage) => cpu(true,prev),
  resourceUsage:()=>rpc("resource_usage",false),
  availableMemory:()=>rpc("process_memory").available,
  constrainedMemory:()=>rpc("process_memory").constrained,
  // Keep rss() independent of JS heap accounting. SpiderMonkey does not
  // expose separate external and ArrayBuffer totals through its GC counters.
  memoryUsage:Object.assign(function memoryUsage() {
    const {rss,heapTotal,heapUsed} = rpc("process_memory_usage");
    return {rss,heapTotal,heapUsed};
  },{rss}),
};

export const machineInfo = {
  cpus:()=>rpc("os_cpus"),
  networkInterfaces:()=>rpc("os_interfaces"),
  freemem:()=>rpc("process_memory").free,
  userInfo(options?: {encoding?: string}) {
    const encoding = options?.encoding;
    const user = rpc("os_user");
    if (typeof encoding === "string" && (encoding === "buffer" || Buffer.isEncoding(encoding))) {
      for (const key of ["username","shell","homedir"]) {
        const bytes = Buffer.from(user[key]);
        user[key] = encoding === "buffer" ? bytes : bytes.toString(encoding);
      }
    }
    return Object.assign(Object.create(null),user);
  },
  getPriority(pid=0) {
    checkPid(pid);
    if (pid !== 0 && pid !== process.pid) priorityError("get",false);
    return rpc("os_priority");
  },
  setPriority(pid: number, priority?: number) {
    if (priority === undefined) {priority=pid;pid=0;}
    checkPid(pid);
    if (typeof priority !== "number") invalid("priority","number",priority);
    if (!Number.isInteger(priority) || priority < -20 || priority > 19)
      throw Object.assign(new RangeError('The value of "priority" is out of range.'),{code:"ERR_OUT_OF_RANGE"});
    if (pid !== 0 && pid !== process.pid) priorityError("set",false);
    try {rpc("os_set_priority",priority);}
    catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EACCES") throw error;
      priorityError("set",true);
    }
  },
};

function checkPid(pid: number) {
  if (typeof pid !== "number") invalid("pid","number",pid);
  if (!Number.isInteger(pid) || pid < -2147483648 || pid > 2147483647)
    throw Object.assign(new RangeError('The value of "pid" is out of range.'),{code:"ERR_OUT_OF_RANGE"});
}
function priorityError(operation: "get"|"set",forbidden:boolean): never {
  const syscall = "uv_os_"+operation+"priority";
  const info = forbidden ? {errno:-13,code:"EACCES",message:"permission denied",syscall}
    : {errno:-3,code:"ESRCH",message:"no such process",syscall};
  throw Object.assign(new Error(`A system error occurred: ${syscall} returned ${info.code} (${info.message})`),
    {name:"SystemError",code:"ERR_SYSTEM_ERROR",info,errno:info.errno,syscall});
}
