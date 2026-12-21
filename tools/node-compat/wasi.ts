// Spec: docs/specs/node-compat.md
// Preview 1 imports only operate on the supplied memory and instance-local descriptors.
import {Buffer} from "node:buffer";

type Options = {
  version: "preview1" | "unstable";
  args?: string[]; env?: Record<string,string | undefined>; preopens?: Record<string,string>;
  stdin?: number; stdout?: number; stderr?: number; returnOnExit?: boolean;
};
type Import = (...args: number[]) => number;
type Instance = {exports: {memory: WebAssembly.Memory; _start?: () => void; _initialize?: () => void}};
const BADF = 8, INVAL = 28, IO = 29, NOSYS = 52, OVERFLOW = 61;
const encoder = new TextEncoder();
function invalid(name: string, type: string): never {
  const kind = name.includes(".") ? "property" : "argument";
  throw Object.assign(new TypeError('The "' + name + '" ' + kind + ' must be of type ' + type),
    {code:"ERR_INVALID_ARG_TYPE"});
}
function object(name: string, value: unknown) {
  if (!value || typeof value !== "object" || Array.isArray(value)) invalid(name,"object");
}
function strings(values: string[]) {
  const data = values.map(value=>encoder.encode(String(value) + "\0"));
  const total = data.reduce((n, value)=>n+value.length,0);
  return {
    sizes(view: DataView, count: number, size: number) {
      view.setUint32(count,data.length,true);
      view.setUint32(size,total,true);
      return 0;
    },
    get(view: DataView, ptr: number, dest: number) {
      for (const value of data) {
        view.setUint32(ptr,dest,true);
        new Uint8Array(view.buffer,dest,value.length).set(value);
        ptr += 4;
        dest += value.length;
      }
      return 0;
    },
  };
}

export class WASI {
  readonly wasiImport: Record<string,Import> = Object.create(null);
  readonly #namespace: string;
  readonly #exit = {};
  #memory?: WebAssembly.Memory;
  #code = 0;

  constructor(options: Options) {
    if (options === undefined) invalid("options.version","string");
    object("options",options);
    const {version,args=[],env={},preopens={},returnOnExit=true,stdin=0,stdout=1,stderr=2} = options;
    if (typeof version !== "string") invalid("options.version","string");
    if (version !== "preview1" && version !== "unstable") {
      throw Object.assign(new TypeError("Invalid options.version"),{code:"ERR_INVALID_ARG_VALUE"});
    }
    this.#namespace = version === "preview1" ? "wasi_snapshot_preview1" : "wasi_unstable";
    if (!Array.isArray(args)) invalid("options.args","Array");
    object("options.env",env);
    object("options.preopens",preopens);
    if (typeof returnOnExit !== "boolean") invalid("options.returnOnExit","boolean");
    for (const [name,fd] of Object.entries({stdin,stdout,stderr})) {
      if (typeof fd !== "number") invalid("options."+name,"number");
      if (!Number.isInteger(fd) || fd < 0 || fd > 0x7fffffff) {
        throw Object.assign(new RangeError("Invalid options."+name),{code:"ERR_OUT_OF_RANGE"});
      }
    }
    const argv = strings(args);
    const environ = strings(Object.entries(env).filter(([,v])=>v !== undefined).map(([k,v])=>k+"="+v));
    const fs = process.getBuiltinModule("fs");
    const files = new Map([[0,stdin],[1,stdout],[2,stderr]]);
    const dirs = new Map<number,Uint8Array>();
    for (const [name,path] of Object.entries(preopens)) {
      try {
        if (!fs.statSync(String(path)).isDirectory()) throw Object.assign(new Error(),{code:"ENOTDIR"});
      } catch (error) {
        const code = "UVWASI_" + ((error as NodeJS.ErrnoException).code ?? "EIO");
        throw Object.assign(new Error(code + ", uvwasi_init"), {code,syscall:"uvwasi_init"});
      }
      dirs.set(3 + dirs.size, encoder.encode(name));
    }

    // Check the entire vector before doing any I/O. A memory.grow between
    // imports can detach the previous buffer, so never cache its views.
    function transfer(view: DataView, write: boolean, fd:number, ptr:number, n:number, result:number) {
      const file = files.get(fd);
      if (file === undefined) return BADF;
      if (result+4 > view.byteLength || ptr+n*8 > view.byteLength) return OVERFLOW;
      const vectors: Uint8Array[] = [];
      if (n > 1024) return INVAL;
      for (let i=0;i<n;i++,ptr+=8) {
        const offset=view.getUint32(ptr,true), length=view.getUint32(ptr+4,true);
        vectors.push(new Uint8Array(view.buffer,offset,length));
      }
      let total = 0;
      for (const bytes of vectors) {
        let count;
        if (write && (file === 1 || file === 2)) {
          (file === 1 ? process.stdout : process.stderr).write(Buffer.from(bytes));
          count = bytes.byteLength;
        } else if (!write && file === 0) {
          const chunk = process.stdin.read(bytes.byteLength) as Buffer | null;
          count = chunk?.length ?? 0;
          if (chunk) bytes.set(chunk);
        } else if (file < 3) return BADF;
        else count = write ? fs.writeSync(file, bytes) : fs.readSync(file, bytes);
        total += count;
        if (count < bytes.byteLength) break;
      }
      view.setUint32(result,total,true);
      return 0;
    }
    type Call = (view: DataView, ...args:number[])=>number;
    const calls: Record<string,Call> = {
      args_get: argv.get, args_sizes_get: argv.sizes,
      environ_get: environ.get, environ_sizes_get: environ.sizes,
      clock_res_get(view,id,out) {
        if (id > 3) return INVAL;
        view.setBigUint64(out,id === 0 ? 1000000n : 1n,true);
        return 0;
      },
      clock_time_get(view,id,_precision,out) {
        if (id > 3) return INVAL;
        const cpu = id === 3 ? process.threadCpuUsage() : id === 2 ? process.cpuUsage() : undefined;
        const ns = cpu ? BigInt(cpu.user+cpu.system)*1000n :
          id === 0 ? BigInt(Date.now())*1000000n : process.hrtime.bigint();
        view.setBigUint64(out,ns,true);
        return 0;
      },
      random_get(view,ptr,len) {
        const dest = new Uint8Array(view.buffer,ptr,len);
        for (let i=0;i<len;i+=65536) {
          const chunk = new Uint8Array(Math.min(len-i,65536));
          dest.set(crypto.getRandomValues(chunk),i);
        }
        return 0;
      },
      fd_prestat_get(view,fd,ptr) {
        const name = dirs.get(fd);
        if (!name) return BADF;
        view.setUint32(ptr,0,true);
        view.setUint32(ptr+4,name.length,true);
        return 0;
      },
      fd_prestat_dir_name(view,fd,ptr,len) {
        const name = dirs.get(fd);
        if (!name) return BADF;
        if (len < name.length) return 37;
        new Uint8Array(view.buffer,ptr,name.length).set(name);
        return 0;
      },
      fd_close(_view,fd) { return files.delete(fd) || dirs.delete(fd) ? 0 : BADF; },
      fd_read: (v,fd,p,n,out)=>transfer(v,false,fd,p,n,out),
      fd_write: (v,fd,p,n,out)=>transfer(v,true,fd,p,n,out),
      proc_exit: (_view,code)=>{
        if (!returnOnExit) process.exit(code);
        this.#code = code;
        throw this.#exit;
      },
      sched_yield: ()=>0,
    };
    const pending = [
      "fd_advise","fd_allocate","fd_datasync","fd_fdstat_get","fd_fdstat_set_flags","fd_fdstat_set_rights",
      "fd_filestat_get","fd_filestat_set_size","fd_filestat_set_times","fd_pread","fd_pwrite","fd_readdir",
      "fd_renumber","fd_seek","fd_sync","fd_tell","path_create_directory","path_filestat_get",
      "path_filestat_set_times","path_link","path_open","path_readlink","path_remove_directory","path_rename",
      "path_symlink","path_unlink_file","poll_oneoff","proc_raise","sock_accept","sock_recv","sock_send","sock_shutdown",
    ];
    for (const name of [...Object.keys(calls),...pending]) {
      this.wasiImport[name] = (...args) => {
        if (!this.#memory) {
          throw Object.assign(new Error("wasi.start() has not been called"), {code:"ERR_WASI_NOT_STARTED"});
        }
        try {
          return calls[name]?.(new DataView(this.#memory.buffer),...args.map(n=>Number(n)>>>0)) ?? NOSYS;
        } catch (error) {
          if (error === this.#exit) throw error;
          if (error instanceof RangeError) return OVERFLOW;
          const code=(error as NodeJS.ErrnoException).code;
          if (code === "EBADF") return BADF;
          if (code === "EACCES") return 2;
          if (code) return IO;
          throw error;
        }
      };
    }
  }
  getImportObject() { return {[this.#namespace]:this.wasiImport}; }
  finalizeBindings(instance: Instance, {memory = instance?.exports?.memory}: {memory?: WebAssembly.Memory} = {}) {
    if (this.#memory) {
      throw Object.assign(new Error("WASI instance has already started"),{code:"ERR_WASI_ALREADY_STARTED"});
    }
    object("instance",instance);
    const exports = instance.exports;
    object("instance.exports",exports);
    if (!(memory instanceof WebAssembly.Memory)) {
      throw Object.assign(new TypeError('"instance.exports.memory" property must be a WebAssembly.Memory object'),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    this.#memory = memory;
  }
  start(instance: Instance) {
    this.finalizeBindings(instance);
    const {_start,_initialize} = instance.exports;
    if (typeof _start !== "function") invalid("instance.exports._start","function");
    if (_initialize !== undefined) invalid("instance.exports._initialize","undefined");
    try { _start(); } catch (error) { if (error !== this.#exit) throw error; }
    return this.#code;
  }
  initialize(instance: Instance) {
    this.finalizeBindings(instance);
    const {_start,_initialize} = instance.exports;
    if (_start !== undefined) invalid("instance.exports._start","undefined");
    if (_initialize !== undefined && typeof _initialize !== "function") invalid("instance.exports._initialize","function");
    _initialize?.();
  }
}
