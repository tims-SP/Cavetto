// Spec: docs/specs/node-compat.md. Only host-approved command aliases are valid.
// stdout and stderr are bounded by the native host before crossing the bridge.
import { EventEmitter } from "node:events";
import { Buffer } from "node:buffer";
import { Readable } from "node:stream";
import { childEvents, rpc } from "./bridge.cjs";
import { bind } from "./async-context.cjs";
import {resistAbort} from "./abort.ts";
import {abortError} from "./events.ts";
import {channel,tracingChannel} from "./diagnostics.ts";

import {fileURLToPath} from "./url-helpers.ts";
import {promisify} from "node:util";
import {entryEnvironment,commandLine,decode,failure,normalize,signalName,type Options,type Result} from "./command-options";
import {launched,exited} from "./process-signals.ts";
export {spawnSync,execSync,execFileSync} from "./command-sync";

type Callback = (error: Error | null, stdout: string | Buffer, stderr: string | Buffer) => void;
const dcChannel=channel("child_process");
const spawnChannel=tracingChannel("child_process.spawn");
function terminationSignal(value: string | number | undefined) {
  const name = value == null ? "SIGTERM" : typeof value === "number" ? signalName(value)
    : typeof value === "string" ? value.toUpperCase() : undefined;
  if (!name || !Object.hasOwn(require("./linux-constants.json").os.signals,name)) {
    throw Object.assign(new TypeError("Unknown signal: "+value),{code:"ERR_UNKNOWN_SIGNAL"});
  }
  if (!["SIGKILL","SIGTERM","SIGINT","SIGHUP"].includes(name)) throw failure("ENOTSUP");
  return name;
}
export class ChildProcess extends EventEmitter {
  readonly stdin = null;
  stdout?: Readable | null;
  stderr?: Readable | null;
  stdio?: (Readable | null)[];
  spawnfile:string|null=null;
  spawnargs?:string[];
  readonly connected=false;
  declare pid?:number;
  exitCode: number | null = null;
  signalCode: string | null = null;
  killed = false;
  #id: number | undefined;
  #complete = false;
  #starting = false;
  #started = false;

  constructor(file?: string, args: string[]=[], options: Options={}, callback?: Callback | null, clusterId?: number) {
    super();
    this.#starting=arguments.length>0;
    try {
      if(dcChannel.hasSubscribers) dcChannel.publish({process:this});
      if(arguments.length) {
        if(typeof file!=="string") throw Object.assign(new TypeError("Expected file"),{code:"ERR_INVALID_ARG_TYPE"});
        this.#start(file,args,options,callback,clusterId);
      }
    } finally {
      this.#starting=false;
    }
  }
  spawn(options:Options & {file:string,args?:string[],envPairs?:string[]}) {
    if(this.#starting) throw failure("EBUSY");
    this.#starting=true;
    try {
      if(!options || typeof options!=="object" || Array.isArray(options))
        throw Object.assign(new TypeError("Expected an options object"),{code:"ERR_INVALID_ARG_TYPE"});
      const {file,args=[],envPairs,...opts}=options;
      if(envPairs!==undefined && !Array.isArray(envPairs) || !Array.isArray(args))
        throw Object.assign(new TypeError("Expected an array"),{code:"ERR_INVALID_ARG_TYPE"});
      if(envPairs?.length) throw failure("EACCES");
      if(this.#started) throw failure("EBUSY");
      // ChildProcess.spawn receives the low-level argv, including argv[0].
      return this.#start(file,args.slice(1),opts);
    } finally {
      this.#starting=false;
    }
  }
  #start(file:string,args:string[],options:Options,callback?:Callback|null,clusterId?:number) {
    const entry=file===process.execPath;
    const {argv,options:opts,entryIpc,deniedPath}=normalize(entry?"cavetto":file,args,options,entry,true);
    options=opts;
    const {signal,encoding="utf8",stdio}=options;
    const killSignal = terminationSignal(options.killSignal);
    const output=(data:Buffer)=>decode(data,encoding);
    this.#started=true;
    this.spawnfile=file;
    this.spawnargs=[file,...argv];
    if(spawnChannel.hasSubscribers) spawnChannel.start.publish({process:this,options:{file,args:this.spawnargs}});
    this.stdout=stdio==="ignore"||entryIpc?null:new Readable({read() {}});
    this.stderr=stdio==="ignore"||entryIpc?null:new Readable({read() {}});
    this.stdio=entryIpc?[null,null,null,null]:[this.stdin,this.stdout,this.stderr];
    const out=this.stdout, err=this.stderr;
    let completeCallback: (() => void) | undefined;
    if (callback) this.once("close", () => { completeCallback?.(); });
    let cancelled = false;
    let unwatch: (() => void) | undefined;
    const abort = () => {
      if (!cancelled && !this.#complete) cancelled = this.kill(killSignal);
    };
    // Capture the host-owned pid locally: the public pid is mutable and may be
    // reused by the host after this launch exits.
    let launchPid: number | undefined;
    let launchId: number | undefined;
    const finish = bind((result: Result) => {
      if (this.#complete) return;
      this.#complete = true;
      if (launchPid !== undefined && launchId !== undefined) exited(launchPid, launchId);
      try { unwatch?.(); } catch { /* Always finish the launch or exit sequence. */ }
      const stdout = Buffer.from(result.stdout ?? "", "base64");
      const stderr = Buffer.from(result.stderr ?? "", "base64");
      if (stdout.length) out?.push(stdout);
      if (stderr.length) err?.push(stderr);
      out?.push(null);
      err?.push(null);
      this.exitCode = result.code ?? null;
      this.signalCode=signalName(result.signal);
      // A later abort cannot turn a launch failure or a rejected kill into a cancellation.
      const reason = result.error ?? (cancelled ? "ABORT_ERR" : undefined);
      const overflow = launchPid !== undefined && reason === "ERR_CHILD_PROCESS_STDIO_MAXBUFFER"
        ? result.overflow : undefined;
      if (overflow && this.signalCode === "SIGKILL") this.killed = true;
      const error = overflow ? Object.assign(new RangeError(overflow+" maxBuffer length exceeded"), {
        code:reason, ...(callback !== undefined && {cmd:[file,...argv].join(" ")}),
      }) : reason === "ABORT_ERR" && signal ? abortError(signal)
        : reason ? failure(reason) : this.exitCode === 0 ? null :
        Object.assign(Error("Child process exited unsuccessfully"), {code:this.exitCode});
      try {
        if (reason && !overflow) {
          if (!callback || this.listenerCount("error")) this.emit("error", error);
          if (callback) callback(error, output(stdout), output(stderr));
          if (cancelled && !result.error) this.emit("exit", this.exitCode, this.signalCode);
        } else {
          // An output limit is observed after a successful spawn. execFile
          // delivers it from close, while spawn still exposes its error event.
          if (callback) completeCallback = () => callback(error, output(stdout), output(stderr));
          try {
            if (overflow && callback === undefined) this.emit("error", error);
          } finally { this.emit("exit", this.exitCode, this.signalCode); }
        }
      } finally {
        queueMicrotask(() => this.emit("close", this.exitCode, this.signalCode));
      }
    });
    if (signal?.aborted) { queueMicrotask(() => finish({error:"ABORT_ERR"})); return -require("./linux-constants.json").os.errno.ECANCELED; }
    let ready = false;
    let pendingAbort = false;
    if (signal && !deniedPath) {
      unwatch = resistAbort(signal, () => {
        if (ready) abort();
        else pendingAbort = true;
      });
      // An override can abort just before attaching the listener.
      try {
        if (signal.aborted) pendingAbort = true;
      } catch (error) {
        try { unwatch(); } catch { /* Preserve the getter failure. */ }
        throw error;
      }
      if (pendingAbort) {
        queueMicrotask(() => finish({error:"ABORT_ERR"}));
        return -require("./linux-constants.json").os.errno.ECANCELED;
      }
    }
    try {
      // A path is never a command alias. Report denial via the usual
      // spawn error sequence without forwarding it to the host.
      if(deniedPath)throw failure("EACCES");
      const timeout=options.timeout || 5000;
      const limit=options.maxBuffer ?? 262144;
      const launch:{id:number,pid:number}=clusterId!==undefined
        ? rpc("cluster_spawn",argv,timeout,limit,entryEnvironment(opts),clusterId)
        : entryIpc ? rpc("entry_ipc_spawn",argv,timeout,limit,entryEnvironment(opts))
        : entry ? rpc("entry_spawn",argv,timeout,limit,entryEnvironment(opts))
        : rpc("child_spawn",file,argv,timeout,limit);
      this.#id=launch.id;
      launchId=launch.id;
      launchPid=launch.pid;
      this.pid=launch.pid;
      launched(launch.pid, launch.id);
      if(clusterId!==undefined || entryIpc) require("./cluster-channel.ts").attachCluster(this,launch.id);
    } catch (error) {
      const code = (error as {code?:string}).code ?? "EIO";
      if(spawnChannel.hasSubscribers) spawnChannel.error.publish({process:this,error:failure(code)});
      queueMicrotask(() => finish({error:code}));
      const errno:Record<string,number>=require("./linux-constants.json").os.errno;
      return -(errno[code]??errno.EIO!);
    }
    if(spawnChannel.hasSubscribers) spawnChannel.end.publish({process:this});
    childEvents.set(this.#id, Object.assign(finish,{referenced:true}));
    queueMicrotask(() => this.emit("spawn"));
    ready = true;
    if (pendingAbort) queueMicrotask(abort);
    return 0;
  }
  #reference(active:boolean) {
    if(this.#complete || this.#id===undefined) return;
    const entry=childEvents.get(this.#id);
    if(entry && entry.referenced!==active) {
      rpc("child_ref",this.#id,active);
      entry.referenced=active;
    }
  }
  ref(){this.#reference(true);}
  unref(){this.#reference(false);}
  [Symbol.dispose](): void {
    if (!this.killed) this.kill();
  }
  kill(value: string | number = "SIGTERM") {
    const signal = terminationSignal(value);
    if (this.#complete || this.#id === undefined) return false;
    const sent:boolean = rpc("child_kill", this.#id,signal);
    this.killed ||= sent;
    return sent;
  }
}

export function spawn(file: string, args: string[] | Options = [], options: Options = {}) {
  return Array.isArray(args) ? new ChildProcess(file, args, options) : new ChildProcess(file, [], args);
}

export function execFile(file: string, args: string[] | Options | Callback = [], options: Options | Callback = {}, callback?: Callback) {
  if (typeof args === "function") return new ChildProcess(file, [], {}, args);
  if (typeof options === "function") { callback = options; options = {}; }
  // null distinguishes an execFile with no callback from plain spawn.
  const completion = callback ?? null;
  return Array.isArray(args) ? new ChildProcess(file, args, options, completion) : new ChildProcess(file, [], args, completion);
}

export function exec(command:string,options:Options|Callback={},callback?:Callback) {
  const {file,args}=commandLine(command);
  return execFile(file,args,options,callback);
}

function withOutput(start:(cb:Callback)=>ChildProcess) {
  let child:ChildProcess|undefined;
  const completion=new Promise<{stdout:string|Buffer,stderr:string|Buffer}>((resolve,reject)=>{
    child=start((err,stdout,stderr)=>{
      if(err) reject(Object.assign(err,{stdout,stderr}));
      else resolve({stdout,stderr});
    });
  });
  return Object.assign(completion,{child});
}
Object.defineProperty(execFile,promisify.custom,{value:(file:string,args?:string[]|Options,opts?:Options)=>
  withOutput(cb=>execFile(file,args,opts,cb))});
Object.defineProperty(exec,promisify.custom,{value:(command:string,options?:Options)=>
  withOutput(cb=>exec(command,options,cb))});

// Fork the host-authorized bundle and argv in an isolated application.
// This transport delivers output on completion and has no IPC channel.
type ForkOptions = Omit<Options,"stdio"> & {stdio?:"inherit"|"ignore"|"pipe"; silent?:boolean};
export function fork(modulePath:string|URL, args:string[]|ForkOptions=[], options:ForkOptions={}) {
  const file=modulePath instanceof URL ? fileURLToPath(modulePath) : modulePath;
  if (typeof file!=="string") throw Object.assign(new TypeError("Expected modulePath"),{code:"ERR_INVALID_ARG_TYPE"});
  if (!Array.isArray(args)) {options=args; args=[];}
  const {silent=false,stdio=silent?"pipe":"inherit",...rest}=options;
  const child=new ChildProcess(process.execPath,[file,...args],{...rest,stdio:stdio==="inherit"?"pipe":stdio});
  if (stdio==="inherit") {
    child.stdout?.pipe(process.stdout,{end:false});
    child.stderr?.pipe(process.stderr,{end:false});
    child.stdout=null;
    child.stderr=null;
    child.stdio=[null,null,null];
  }
  return child;
}
