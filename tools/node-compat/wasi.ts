// Spec: docs/specs/node-compat.md
// Preview 1 imports only operate on the supplied memory and instance-local descriptors.
import {Buffer} from "node:buffer";
import {rpc, taskSync} from "./bridge.cjs";
import {MAX as fileByteLimit} from "./fs-write-args.cjs";
import {standardReadiness} from "./stdio.ts";
import {clockNow, clockResolution, pollOneoff, POLL_FD_READWRITE} from "./wasi-poll.ts";
import {
  adviseDirectory, directoryEntries, directoryMetadata, directoryRights, directoryStat, directoryTimes,
  fileRights, pathNames, pathOperations, syncDirectory, uint64, validTimeFlags, writeStat,
  type Directory, type Rights,
} from "./wasi-path.ts";

type Options = {
  version: "preview1" | "unstable";
  args?: string[]; env?: Record<string,string | undefined>; preopens?: Record<string,string>;
  stdin?: number; stdout?: number; stderr?: number; returnOnExit?: boolean;
};
type Import = (...args: (number|bigint)[]) => number;
type Instance = {exports: {memory: WebAssembly.Memory; _start?: () => void; _initialize?: () => void}};
const BADF = 8, NOTCAPABLE = 76, INVAL = 28, IO = 29, NOSYS = 52, NOTSUP = 58, OVERFLOW = 61;
const encoder = new TextEncoder();
const errno: Record<string,number> = {
  EACCES:2, EAGAIN:6, EBADF:BADF, EBUSY:10, EEXIST:20, EFBIG:22, EILSEQ:25, EINTR:27, EINVAL:INVAL,
  EISDIR:31, ELOOP:32, EMFILE:33, ENAMETOOLONG:37, ENFILE:41, ENOBUFS:42, ENOENT:44,
  ENOSPC:51, ENOSYS:NOSYS, ENOTDIR:54, ENOTEMPTY:55, ENOTSUP:NOSYS, EOVERFLOW:OVERFLOW,
  EPERM:63, EPIPE:64, EROFS:69, ESPIPE:70, EXDEV:75, ENOTCAPABLE:NOTCAPABLE,
};
// JS can call these imports directly. Like Node's WASI binding, check arity
// and integer types before coercion can select another descriptor or pointer.
type Signature = readonly [arity:number,wide?:number,secondWide?:number];
const importSignatures: Record<string,Signature> = {
  args_get:[2], args_sizes_get:[2], environ_get:[2], environ_sizes_get:[2],
  clock_res_get:[2], clock_time_get:[3,1], random_get:[2], proc_exit:[1], proc_raise:[1],
  fd_advise:[4,1,2], fd_allocate:[3,1,2], fd_close:[1], fd_datasync:[1],
  fd_fdstat_get:[2], fd_fdstat_set_flags:[2], fd_fdstat_set_rights:[3,1,2],
  fd_filestat_get:[2], fd_filestat_set_size:[2,1], fd_filestat_set_times:[4,1,2],
  fd_pread:[5,3], fd_prestat_get:[2], fd_prestat_dir_name:[3], fd_pwrite:[5,3],
  fd_read:[4], fd_readdir:[5,3], fd_renumber:[2], fd_seek:[4,1],
  fd_sync:[1], fd_tell:[2], fd_write:[4], poll_oneoff:[4], sched_yield:[0],
  sock_accept:[3], sock_recv:[6], sock_send:[5], sock_shutdown:[2],
};
function validArguments(signature:Signature, args:(number|bigint)[]) {
  const [arity,wide,secondWide] = signature;
  if (args.length !== arity) return false;
  for (let i=0;i<arity;i++) {
    const value = args[i];
    if (i === wide || i === secondWide) {
      if (typeof value !== "bigint") return false;
    } else if (typeof value !== "number" || !Number.isInteger(value) || value < 0 || value > 0xffffffff) {
      return false;
    }
  }
  return true;
}
function invalid(name: string, type: string): never {
  const kind = name.includes(".") ? "property" : "argument";
  throw Object.assign(new TypeError('The "' + name + '" ' + kind + ' must be of type ' + type),
    {code:"ERR_INVALID_ARG_TYPE"});
}
function object(name: string, value: unknown) {
  if (!value || typeof value !== "object" || Array.isArray(value)) invalid(name,"object");
}
function strings(values: string[]) {
  // uvwasi copies C strings at construction, stopping at the first NUL.
  const data = values.map(value=>encoder.encode(String(value).split("\0",1)[0] + "\0"));
  const total = data.reduce((n, value)=>n+value.length,0);
  return {
    sizes(view: DataView, count: number, size: number) {
      if (count + 4 > view.byteLength || size + 4 > view.byteLength) return OVERFLOW;
      view.setUint32(count,data.length,true);
      view.setUint32(size,total,true);
      return 0;
    },
    get(view: DataView, ptr: number, dest: number) {
      if (ptr >= view.byteLength || ptr + data.length * 4 > view.byteLength ||
          dest >= view.byteLength || dest + total > view.byteLength) return OVERFLOW;
      // Commit the data before pointers, including when the two guest
      // buffers overlap. No writes may occur until both ranges fit.
      const bytes = new Uint8Array(view.buffer,dest,total);
      let offset = 0;
      for (const value of data) {
        bytes.set(value,offset);
        offset += value.length;
      }
      for (const value of data) {
        view.setUint32(ptr,dest,true);
        ptr += 4;
        dest += value.length;
      }
      return 0;
    },
  };
}

type Entry = {
  name: string; nameBytes?: string; file: boolean; directory: boolean; symlink: boolean; socket: boolean;
};

// Use the nonrecursive, budgeted host listing in provider order. No cached
// names survive a rights reduction, host revocation or descriptor replacement.
function readDirectory(view: DataView, dir: Directory, ptr: number, size: number, cookie: bigint, out: number) {
  const entries: Entry[] = directoryEntries(dir);
  let used = 0;
  for (let i = Number(BigInt.asUintN(64,cookie)); i < entries.length && used < size; i++) {
    // uvwasi counts an incomplete header without modifying its bytes.
    if (size - used < 24) {
      used = size;
      break;
    }
    const entry = entries[i]!;
    const name = entry.nameBytes ? Buffer.from(entry.nameBytes,"base64") : encoder.encode(entry.name);
    const type = entry.file ? 4 : entry.directory ? 3 : entry.symlink ? 7 : entry.socket ? 6 : 0;
    const pos = ptr + used;
    view.setBigUint64(pos,BigInt(i + 1),true);
    view.setBigUint64(pos + 8,0n,true);
    view.setUint32(pos + 16,name.length,true);
    view.setUint8(pos + 20,type);
    used += 24;
    const count = Math.min(size - used,name.length);
    new Uint8Array(view.buffer,ptr + used,count).set(name.subarray(0,count));
    used += count;
  }
  view.setUint32(out,used,true);
  return 0;
}

export class WASI {
  readonly wasiImport: Record<string,Import> = Object.create(null);
  readonly #namespace: string;
  readonly #exit = {};
  #memory?: WebAssembly.Memory;
  #code: unknown = 0;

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
    const dirs = new Map<number,Directory>();
    for (const [name,path] of Object.entries(preopens)) {
      try {
        const source = String(path);
        const stat = fs.statSync(source,{bigint:true});
        if (!stat.isDirectory()) throw Object.assign(new Error(),{code:"ENOTDIR"});
        // The host opens this virtual path and checks its identity before
        // resolving any relative operation, even after a process.chdir().
        dirs.set(3 + dirs.size,{
          name:encoder.encode(name), path:fs.realpathSync.native(source),
          dev:stat.dev?.toString(), ino:stat.ino?.toString(),
        });
      } catch (error) {
        const code = "UVWASI_" + ((error as NodeJS.ErrnoException).code ?? "EIO");
        throw Object.assign(new Error(code + ", uvwasi_init"), {code,syscall:"uvwasi_init"});
      }
    }

    const required: Readonly<Record<string, bigint>> = {
      fd_datasync: 1n, fd_read: 2n, fd_seek: 4n, fd_fdstat_set_flags: 8n,
      fd_sync: 16n, fd_tell: 32n, fd_write: 64n, fd_advise: 128n, fd_allocate: 256n,
      fd_filestat_get: 1n << 21n, fd_filestat_set_size: 1n << 22n,
      fd_filestat_set_times: 1n << 23n, fd_pread: 6n, fd_pwrite: 68n,
    };
    const reduced = new Map<number, Rights>();
    function rights(fd: number): Rights | undefined {
      const stored = reduced.get(fd);
      if (stored) return stored;
      const file = files.get(fd);
      if (file === undefined) return dirs.has(fd) ? directoryRights : undefined;
      // Only the provider descriptor, not its guest slot, determines
      // direction. Virtual streams cannot seek, inherit or change flags.
      if (file < 3) return {base:POLL_FD_READWRITE | (file === 0 ? 2n : 64n), inheriting:0n};
      // These are uvwasi's maximum rights. The file's actual open mode
      // and Rune grant are enforced separately by every host operation.
      return fileRights;
    }
    const paths = pathOperations(this,files,dirs,reduced,rights);
    function closeReplaced(fd: number) {
      const file = files.get(fd);
      if (file === undefined || file < 3) return;
      // Two configured streams may still refer to one provider file. This
      // includes both the source of a move and an unrelated third stream.
      for (const [other,handle] of files) {
        if (other !== fd && handle === file) return;
      }
      fs.closeSync(file);
    }
    function checkDescriptor(fd: number) {
      const file = files.get(fd);
      if (file !== undefined && file >= 3) taskSync("fs.fd.stat",[file,false]);
      const dir = dirs.get(fd);
      if (dir) directoryMetadata(dir);
    }
    function setRights(fd: number, base: unknown, inheriting: unknown): number {
      const current = rights(fd);
      if (!current) return BADF;
      if (!uint64(base) || !uint64(inheriting)) return INVAL;
      if ((base & ~current.base) !== 0n || (inheriting & ~current.inheriting) !== 0n) return NOTCAPABLE;
      checkDescriptor(fd);
      reduced.set(fd, {base, inheriting});
      return 0;
    }
    function fdStat(view: DataView, fd: number, out: number): number {
      if (out < 0 || out + 24 > view.byteLength) return OVERFLOW;
      const current = rights(fd);
      if (!current) return BADF;
      const file = files.get(fd);
      // Directory descriptors store identities, not pinned handles. Check
      // the grant and both identities before publishing any guest bytes.
      const dir = dirs.get(fd);
      if (dir) directoryMetadata(dir);
      // An embedded stream is not a regular file or a host TTY. Expose
      // the virtual endpoint's actual rights with UNKNOWN type and no flags.
      const type = file === undefined ? 3 : file < 3 ? 0 : 4;
      const flags = file === undefined ? 0x8000 : file < 3 ? 0 : taskSync("fs.fd.status",[file]);
      view.setUint8(out, type);
      // Bytes 1 and 4..7 are padding and are preserved.
      view.setUint16(out + 2, flags, true);
      view.setBigUint64(out + 8, current.base, true);
      view.setBigUint64(out + 16, current.inheriting, true);
      return 0;
    }
    function withFile(fd:number, action:(file:number)=>number) {
      const file = files.get(fd);
      if (file === undefined) return dirs.has(fd) ? NOTCAPABLE : BADF;
      // Only a provider-owned virtual file may be passed to descriptor tasks.
      if (file < 3) return NOTCAPABLE;
      return action(file);
    }
    function setTimes(fd:number,at:unknown,mt:unknown,flags:number):number {
      if (!validTimeFlags(flags) || !uint64(at) || !uint64(mt)) return INVAL;
      const dir = dirs.get(fd);
      if (dir) return directoryTimes(dir,at,mt,flags);
      return withFile(fd,file=>{
        const current = fs.fstatSync(file,{bigint:true});
        const now = BigInt(Date.now()) * 1000000n;
        const atNs = flags & 1 ? at : flags & 2 ? now : current.atimeNs;
        const mtNs = flags & 4 ? mt : flags & 8 ? now : current.mtimeNs;
        fs.futimesSync(file,Number(atNs / 1000000000n),Number(mtNs / 1000000000n));
        return 0;
      });
    }
    function seek(view:DataView, fd:number, offset:bigint, whence:number, dest:number) {
      if (dest+8 > view.byteLength) return OVERFLOW;
      return withFile(fd,file=>{
        // Decimal strings carry the signed i64 and the result across JSON losslessly.
        const value = taskSync("fs.fd.seek",[file,offset.toString(),whence]);
        view.setBigUint64(dest,BigInt(value),true);
        return 0;
      });
    }

    // Check the entire vector before doing any I/O. A memory.grow between
    // imports can detach the previous buffer, so never cache its views.
    function ioVectors(view: DataView, ptr: number, n: number, result: number) {
      if (result+4 > view.byteLength || ptr >= view.byteLength || ptr+n*8 > view.byteLength) return OVERFLOW;
      if (n > 1024) return INVAL;
      const vectors: Uint8Array[] = [];
      for (let i=0;i<n;i++,ptr+=8) {
        const offset=view.getUint32(ptr,true), length=view.getUint32(ptr+4,true);
        if (offset >= view.byteLength || offset+length > view.byteLength) return OVERFLOW;
        vectors.push(new Uint8Array(view.buffer,offset,length));
      }
      return vectors;
    }
    // WASI has no socket preopens. Reject missing IDs separately from
    // file and directory descriptors, none of which can lend socket rights.
    function socketError(fd:number) {
      return rights(fd) ? NOTCAPABLE : BADF;
    }
    const exit = this.#exit;
    function transfer(view: DataView, write: boolean, fd:number, ptr:number, n:number, result:number, position?:number) {
      const file = files.get(fd);
      if (file === undefined) return dirs.has(fd) ? NOTCAPABLE : BADF;
      const vectors = ioVectors(view,ptr,n,result);
      if (typeof vectors === "number") return vectors;
      if (position !== undefined && file < 3) return NOTCAPABLE;
      // Match the native readv/writev budget. Even overlapping slices
      // count separately, since each one transfers its bytes again.
      let requested = 0;
      for (const bytes of vectors) {
        requested += bytes.byteLength;
        if (requested > fileByteLimit) return OVERFLOW;
      }
      if (!vectors.length) checkDescriptor(fd);
      let total = 0;
      for (const bytes of vectors) {
        let count;
        if (file >= 3) {
          if (position !== undefined && total > Number.MAX_SAFE_INTEGER - position) {
            if (!total) return OVERFLOW;
            break;
          }
          // The provider advances the cursor only for unpositioned I/O.
          // Both forms can complete a prefix before a later vector fails.
          const offset = position === undefined ? null : position + total;
          try {
            count = write ? fs.writeSync(file, bytes, 0, bytes.byteLength, offset)
              : fs.readSync(file, bytes, 0, bytes.byteLength, offset);
          } catch (error) {
            if (!total || error === exit) throw error;
            const code = (error as NodeJS.ErrnoException)?.code;
            if (!code || !Object.hasOwn(errno,code)) throw error;
            break;
          }
        } else if (write && (file === 1 || file === 2)) {
          const output = file === 1 ? process.stdout : process.stderr;
          if (output.destroyed || output.errored || output.writableEnded) {
            if (!total) return errno.EPIPE!;
            break;
          }
          if (output.writableNeedDrain) {
            if (!total) return errno.EAGAIN!;
            break;
          }
          // A false return accepts this vector, but no further bytes until drain.
          const writable = output.write(Buffer.from(bytes));
          total += bytes.byteLength;
          if (!writable) break;
          continue;
        } else if (!write && file === 0) {
          if (!bytes.byteLength) continue;
          const input = process.stdin;
          if (input.readableObjectMode || input.readableEncoding) return NOTCAPABLE;
          if (!input.readableLength) input.read(0);
          // Readable.read(n) may return null when some, but fewer than n,
          // bytes are available. Report a short read rather than false EOF.
          const length = Math.min(input.readableLength,bytes.byteLength);
          const chunk = length ? input.read(length) as Buffer | null : null;
          if (!chunk) {
            const state = standardReadiness(file);
            if (total || state === "eof") break;
            return state === "error" ? IO : errno.EAGAIN!;
          }
          count = chunk.byteLength;
          bytes.set(chunk);
        } else return BADF;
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
        if (!Number.isInteger(out) || out + 8 > view.byteLength) return OVERFLOW;
        if (id > 3) return INVAL;
        view.setBigUint64(out,clockResolution(id),true);
        return 0;
      },
      clock_time_get(view,id,_precision,out) {
        if (!Number.isInteger(out) || out + 8 > view.byteLength) return OVERFLOW;
        if (id > 3) return INVAL;
        view.setBigUint64(out,clockNow(id),true);
        return 0;
      },
      poll_oneoff: (v,input,output,count,result)=>pollOneoff(v,input,output,count,result,files,rights),
      random_get(view,ptr,len) {
        if (ptr >= view.byteLength || ptr + len > view.byteLength) return OVERFLOW;
        const dest = new Uint8Array(view.buffer,ptr,len);
        for (let i=0;i<len;i+=65536) {
          const chunk = new Uint8Array(Math.min(len-i,65536));
          dest.set(crypto.getRandomValues(chunk),i);
        }
        return 0;
      },
      fd_prestat_get(view,fd,ptr) {
        if (ptr + 8 > view.byteLength) return OVERFLOW;
        const dir = dirs.get(fd);
        if (!dir?.name) return files.has(fd) || dir ? INVAL : BADF;
        directoryMetadata(dir);
        // The preview1 tag is one byte. Leave the three padding bytes intact.
        view.setUint8(ptr,0);
        view.setUint32(ptr+4,dir.name.length,true);
        return 0;
      },
      fd_prestat_dir_name(view,fd,ptr,len) {
        if (ptr >= view.byteLength || ptr + len > view.byteLength) return OVERFLOW;
        const dir = dirs.get(fd);
        if (!dir?.name) return BADF;
        if (len < dir.name.length) return 42; // ENOBUFS
        directoryMetadata(dir);
        new Uint8Array(view.buffer,ptr,dir.name.length).set(dir.name);
        return 0;
      },
      fd_close(_view,fd) {
        paths.close(fd);
        reduced.delete(fd);
        return files.delete(fd) || dirs.delete(fd) ? 0 : BADF;
      },
      fd_fdstat_get: fdStat,
      fd_fdstat_set_flags: (_v,fd,flags)=>withFile(fd,file=>{
        taskSync("fs.fd.setFlags",[file,flags]);
        return 0;
      }),
      fd_renumber(_v,from,to) {
        // Node 24 uvwasi_fd_table_renumber handles equality before lookup.
        if (from === to) return 0;
        const file = files.get(from), dir = dirs.get(from);
        if (file === undefined && dir === undefined) return BADF;
        if (!files.has(to) && !dirs.has(to)) return BADF;
        // A stale source must not close a live target. Check it even
        // when the guest slot survived replacement or host revocation.
        checkDescriptor(from);
        closeReplaced(to);
        paths.move(from,to);
        const limit = reduced.get(from);
        if (limit) reduced.set(to,limit);
        else reduced.delete(to);
        reduced.delete(from);
        if (file !== undefined) {
          files.delete(from); dirs.delete(to); files.set(to,file);
        } else {
          dirs.delete(from); files.delete(to); dirs.set(to,dir!);
        }
        return 0;
      },
      fd_read: (v,fd,p,n,out)=>transfer(v,false,fd,p,n,out),
      fd_write: (v,fd,p,n,out)=>transfer(v,true,fd,p,n,out),
      fd_pread: (v,fd,p,n,off,out)=>transfer(v,false,fd,p,n,out,off),
      fd_pwrite: (v,fd,p,n,off,out)=>transfer(v,true,fd,p,n,out,off),
      fd_tell: (v,fd,out)=>seek(v,fd,0n,1,out),
      fd_filestat_get(v,fd,out) {
        if (out + 64 > v.byteLength) return OVERFLOW;
        const dir = dirs.get(fd);
        if (dir) return directoryStat(v,dir,out);
        return withFile(fd,file=>writeStat(v,out,fs.fstatSync(file,{bigint:true})));
      },
      fd_filestat_set_size: (_v,fd,size)=>withFile(fd,file=>{ fs.ftruncateSync(file,size); return 0; }),
      fd_sync(_v,fd) {
        const dir = dirs.get(fd);
        if (dir) return syncDirectory(dir);
        return withFile(fd,file=>{ fs.fsyncSync(file); return 0; });
      },
      fd_datasync: (_v,fd)=>withFile(fd,file=>{ fs.fdatasyncSync(file); return 0; }),
      proc_exit: (_view,code)=>process.exit(code),
      // Sending signals to the process shared by applications is unavailable.
      proc_raise: ()=>NOSYS,
      sched_yield: ()=>rpc("wasi_sched_yield") === true ? 0 : NOSYS,
      sock_accept(view,fd,flags,out) {
        if (flags & ~4) return NOTSUP; // Only NONBLOCK is defined for accept.
        if (out + 4 > view.byteLength) return OVERFLOW;
        return socketError(fd);
      },
      sock_recv(view,fd,ptr,n,flags,out,flagsOut) {
        if (flagsOut + 4 > view.byteLength) return OVERFLOW;
        const vectors = ioVectors(view,ptr,n,out);
        if (typeof vectors === "number") return vectors;
        return flags ? NOTSUP : socketError(fd);
      },
      sock_send(view,fd,ptr,n,flags,out) {
        const vectors = ioVectors(view,ptr,n,out);
        if (typeof vectors === "number") return vectors;
        return flags ? INVAL : socketError(fd);
      },
      sock_shutdown: (_view,fd)=>socketError(fd),
    };
    for (const name of [...Object.keys(importSignatures),...pathNames]) {
      const signature = importSignatures[name];
      this.wasiImport[name] = (...args) => {
        if (signature && !validArguments(signature,args)) return INVAL;
        if (!this.#memory) {
          throw Object.assign(new Error("wasi.start() has not been called"), {code:"ERR_WASI_NOT_STARTED"});
        }
        try {
          const view = new DataView(this.#memory.buffer);
          const u32 = (n:number|bigint|undefined)=>Number(n)>>>0;
          const fd = u32(args[0]);
          if (pathNames.includes(name)) return paths.invoke(name,view,args);
          if (name === "fd_readdir") {
            const ptr = u32(args[1]), size = u32(args[2]), cookie = args[3], out = u32(args[4]);
            if (typeof cookie !== "bigint") return INVAL;
            if (ptr >= view.byteLength || ptr + size > view.byteLength || out + 4 > view.byteLength) return OVERFLOW;
            const current = rights(fd);
            if (!current) return BADF;
            if (!(current.base & (1n << 14n))) return NOTCAPABLE;
            const dir = dirs.get(fd);
            return dir ? readDirectory(view,dir,ptr,size,cookie,out) : BADF;
          }
          if (name === "fd_fdstat_set_rights") return setRights(fd,args[1],args[2]);
          const need = required[name];
          if (need !== undefined) {
            const current = rights(fd);
            if (!current) return BADF;
            if ((current.base & need) !== need) return NOTCAPABLE;
          }
          if (name === "fd_seek") {
            const offset = args[1];
            if (typeof offset !== "bigint" || BigInt.asIntN(64,offset) !== offset) return INVAL;
            return seek(view,u32(args[0]),offset,u32(args[2]),u32(args[3]));
          }
          if (name === "fd_filestat_set_times") {
            return setTimes(u32(args[0]),args[1],args[2],u32(args[3]));
          }
          if (name === "fd_allocate" || name === "fd_advise") {
            const [,offset,length] = args;
            if (typeof offset !== "bigint" || typeof length !== "bigint" || offset < 0n || length < 0n) return INVAL;
            if (offset + length > BigInt(Number.MAX_SAFE_INTEGER)) return OVERFLOW;
            const dir = dirs.get(fd);
            if (dir && name === "fd_advise") return adviseDirectory(dir,Number(offset),Number(length),u32(args[3]));
            return withFile(fd,file=>{
              const range = [file,Number(offset),Number(length)];
              if (name === "fd_allocate") taskSync("fs.fd.allocate",range);
              else taskSync("fs.fd.advise",[...range,u32(args[3])]);
              return 0;
            });
          }
          const position = name === "fd_pread" || name === "fd_pwrite" ? 3 :
            name === "fd_filestat_set_size" ? 1 : -1;
          const values = args.map(u32);
          if (position >= 0) {
            const value = args[position];
            if (typeof value !== "bigint" || value < 0n) return INVAL;
            if (value > BigInt(Number.MAX_SAFE_INTEGER)) return OVERFLOW;
            values[position] = Number(value);
          }
          return calls[name]?.(view,...values) ?? NOSYS;
        } catch (error) {
          if (error === this.#exit) throw error;
          if (error instanceof RangeError) return OVERFLOW;
          const code=(error as NodeJS.ErrnoException).code;
          if (code) return Object.hasOwn(errno,code) ? errno[code]! : IO;
          throw error;
        }
      };
    }
    // Like Node, the default return path is independent of memory and ABI coercion.
    if (returnOnExit) {
      this.wasiImport.proc_exit = (code:unknown):never => {
        this.#code = code;
        throw this.#exit;
      };
    }
  }
  #boundInstance!: Instance;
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
    this.#boundInstance = instance;
  }
  start(instance: Instance) {
    this.finalizeBindings(instance);
    const {_start,_initialize} = this.#boundInstance.exports;
    if (typeof _start !== "function") invalid("instance.exports._start","function");
    if (_initialize !== undefined) invalid("instance.exports._initialize","undefined");
    try { _start(); } catch (error) { if (error !== this.#exit) throw error; }
    return this.#code;
  }
  initialize(instance: Instance) {
    this.finalizeBindings(instance);
    const {_start,_initialize} = this.#boundInstance.exports;
    if (_start !== undefined) invalid("instance.exports._start","undefined");
    if (_initialize !== undefined && typeof _initialize !== "function") invalid("instance.exports._initialize","function");
    _initialize?.();
  }
}
