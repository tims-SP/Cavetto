// Spec: docs/specs/node-compat.md
// WASI preview1 operates on guest descriptor numbers. Only the native
// filesystem provider resolves a relative path against a checked directory.
import {Buffer} from "node:buffer";
import type {BigIntStats} from "node:fs";
import {taskSync} from "./bridge.cjs";

type Identity = {path:string; dev?:string; ino?:string};
export type Directory = Identity & {name?:Uint8Array; root?:Identity};
export type Rights = {base:bigint; inheriting:bigint};
export const directoryRights = {base:0xfbffe98n, inheriting:0xfffffffn};
export const fileRights = {base:0x8e001ffn, inheriting:0n};
const BADF = 8, INVAL = 28, NOSYS = 52, OVERFLOW = 61, NOTCAPABLE = 76;
const READLINK = 1n << 15n, OPEN = 1n << 13n, STAT = 1n << 18n;
const CREATE_FILE = 1n << 10n, SET_SIZE = 1n << 19n;
const LINK_TARGET = 1n << 12n, RENAME_TARGET = 1n << 17n;
const WRITE_ACCESS = 1n | 64n | 256n | (1n << 22n);
const pathSignatures: Record<string,readonly [right:bigint,arity:number,i64Pair?:number]> = {
  path_create_directory: [1n << 9n,3], path_open: [OPEN,9,5], path_readlink: [READLINK,6],
  path_filestat_get: [STAT,5], path_remove_directory: [1n << 25n,3], path_unlink_file: [1n << 26n,3],
  path_filestat_set_times: [1n << 20n,7,4], path_symlink: [1n << 24n,5],
  path_link: [1n << 11n,7], path_rename: [1n << 16n,6],
};
export const pathNames = Object.keys(pathSignatures);
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", {fatal:true, ignoreBOM:true});

export function uint64(value:unknown): value is bigint {
  return typeof value === "bigint" && value >= 0n && value <= 0xffffffffffffffffn;
}

export function validTimeFlags(flags:number) {
  return Number.isInteger(flags) && flags >= 0 && flags <= 15 && (flags & 3) !== 3 && (flags & 12) !== 12;
}

function relative(view: DataView, ptr:number, length:number): string | number {
  if (ptr >= view.byteLength || ptr + length > view.byteLength) return OVERFLOW;
  if (!length) return 44; // ENOENT
  if (length >= 4096) return 37; // Linux PATH_MAX includes the terminator.
  let name: string;
  try {
    name = decoder.decode(new Uint8Array(view.buffer,ptr,length).slice());
  } catch { return 25; } // EILSEQ
  if (name.includes("\0")) return INVAL;
  if (name.startsWith("/") || name.split("/").includes("..")) return NOTCAPABLE;
  return name;
}

function target(dir: Directory, name: string) {
  const {path,dev,ino} = dir.root ?? dir;
  if (!dev || !ino || !dir.dev || !dir.ino) {
    throw Object.assign(new Error("Missing directory identity"), {code:"ENOTSUP"});
  }
  return [dir.path,dir.dev,dir.ino,name,{path,dev,ino}];
}

function sameIdentity(a:Identity,b:Identity) {
  return a.path === b.path && a.dev === b.dev && a.ino === b.ino;
}

export function directoryEntries(dir: Directory) {
  return taskSync("fs.wasi.readdir",target(dir,"."));
}

export function adviseDirectory(dir: Directory, offset: number, length: number, hint: number) {
  taskSync("fs.wasi.advise",[...target(dir,"."),offset,length,hint]);
  return 0;
}

export function syncDirectory(dir: Directory) {
  taskSync("fs.wasi.sync",target(dir,"."));
  return 0;
}

// Preview 1 filestat includes padding between the file type and link count.
export function writeStat(view: DataView, out: number, stat: BigIntStats) {
  const type = stat.isFile() ? 4 : stat.isDirectory() ? 3 : stat.isCharacterDevice() ? 2 :
    stat.isBlockDevice() ? 1 : stat.isSymbolicLink() ? 7 : stat.isSocket() ? 6 : 0;
  view.setBigUint64(out,stat.dev,true);
  view.setBigUint64(out+8,stat.ino,true);
  view.setUint8(out+16,type);
  view.setBigUint64(out+24,stat.nlink,true);
  view.setBigUint64(out+32,stat.size,true);
  view.setBigUint64(out+40,stat.atimeNs,true);
  view.setBigUint64(out+48,stat.mtimeNs,true);
  view.setBigUint64(out+56,stat.ctimeNs,true);
  return 0;
}

export function directoryTimes(dir: Directory, access: bigint, modified: bigint, flags: number, name=".", follow=true) {
  taskSync("fs.wasi.times",[...target(dir,name),access.toString(),modified.toString(),flags,follow]);
  return 0;
}

export function directoryMetadata(dir: Directory, name=".", follow=true) {
  return taskSync("fs.wasi.stat",[...target(dir,name),follow]);
}

export function directoryStat(view: DataView, dir: Directory, out: number, name=".", follow=true) {
  if (out + 64 > view.byteLength) return OVERFLOW;
  const metadata = directoryMetadata(dir,name,follow);
  const {Stats} = require("./fs-stats.cjs");
  return writeStat(view,out,Stats.fromMetadata(metadata,{bigint:true}));
}

// Files opened by the guest own generation-scoped provider IDs. Never
// collect a caller-supplied stream, including one moved by fd_renumber.
const abandoned = new FinalizationRegistry<Map<number,number | undefined>>(opened => {
  for (const file of opened.values()) {
    if (file !== undefined) {
      try { taskSync("fs.fd.close",[file]); } catch { /* provider already retired */ }
    }
  }
});

export function pathOperations(
  instance: object, files: Map<number,number>, dirs: Map<number,Directory>,
  reduced: Map<number,Rights>, rights: (fd:number)=>Rights | undefined,
) {
  const opened = new Map<number,number | undefined>();
  abandoned.register(instance,opened);

  function close(fd:number) {
    const file = opened.get(fd);
    if (file !== undefined) taskSync("fs.fd.close",[file]);
    opened.delete(fd);
  }
  function move(from:number,to:number) {
    // fd_renumber has already closed the destination provider file.
    opened.delete(to);
    if (opened.has(from)) opened.set(to,opened.get(from));
    opened.delete(from);
  }

  type OpenResult = {file:number} | {directory:Identity};
  function open(view:DataView, dir:Directory, current:Rights, name:string, follow:boolean,
                flags:number, base:unknown, inheriting:unknown, fdflags:number, out:number) {
    if (out + 4 > view.byteLength) return OVERFLOW;
    if (flags > 15 || fdflags > 31 || !uint64(base) || !uint64(inheriting)) return INVAL;
    // uvwasi requires these additional rights on the parent *before*
    // creating or truncating. Only the requested subset reaches the child.
    const create = flags & 1, truncate = flags & 8, append = fdflags & 1;
    const required = OPEN | (create ? CREATE_FILE : 0n) | (truncate ? SET_SIZE : 0n);
    let inherit = base | inheriting;
    if (fdflags & 2) inherit |= 1n; // DSYNC
    if (fdflags & 24) inherit |= 16n; // RSYNC or SYNC
    if ((base & WRITE_ACCESS) && !append && !truncate) inherit |= 4n; // seek
    if ((required & ~current.base) || (inherit & ~current.inheriting)) return NOTCAPABLE;
    // The provider's descriptor budget also bounds guest-owned directory records.
    if (opened.size >= 128) return 33; // EMFILE
    let fd = 3;
    while (files.has(fd) || dirs.has(fd)) fd++;
    const result: OpenResult = taskSync("fs.wasi.open",[
      ...target(dir,name),follow,flags,Number(base),fdflags,
    ]);
    const maximum = "file" in result ? fileRights : directoryRights;
    if ("file" in result) {
      files.set(fd,result.file);
      opened.set(fd,result.file);
    } else {
      dirs.set(fd,{...result.directory,root:dir.root ?? dir});
      opened.set(fd,undefined);
    }
    reduced.set(fd,{base:base & maximum.base, inheriting:inheriting & maximum.inheriting});
    view.setUint32(out,fd,true);
    return 0;
  }

  function invoke(op:string, view:DataView, args:(number|bigint)[]) {
    // Imports are also callable from JS. Do not coerce a missing or invalid
    // output pointer to address zero and then perform a filesystem mutation.
    const [needed,arity,i64Pair] = pathSignatures[op]!;
    if (args.length !== arity) return INVAL;
    for (let i=0;i<arity;i++) {
      const value = args[i];
      if (i64Pair !== undefined && (i === i64Pair || i === i64Pair + 1)) {
        if (typeof value !== "bigint") return INVAL;
        continue;
      }
      if (typeof value !== "number" || !Number.isInteger(value) || value < -0x80000000 || value > 0xffffffff) return INVAL;
    }
    const at = (i:number)=>Number(args[i]) >>> 0;
    // path_symlink starts with the link target, before the directory fd.
    const fdIndex = op === "path_symlink" ? 2 : 0;
    const fd = at(fdIndex), current = rights(fd);
    if (!current) return BADF;
    if (!(current.base & needed)) return NOTCAPABLE;
    const dir = dirs.get(fd);
    if (!dir) return BADF;
    const lookup = op === "path_open" || op === "path_filestat_get" ||
      op === "path_filestat_set_times" || op === "path_link";
    if (lookup && at(1) > 1) return INVAL;
    const first = fdIndex + (lookup ? 2 : 1);
    const name = relative(view,at(first),at(first + 1));
    if (typeof name === "number") return name;
    switch (op) {
      case "path_filestat_get":
        return directoryStat(view,dir,at(4),name,at(1) === 1);
      case "path_filestat_set_times": {
        const access = args[4], modified = args[5], flags = at(6);
        if (!uint64(access) || !uint64(modified) || !validTimeFlags(flags)) return INVAL;
        return directoryTimes(dir,access,modified,flags,name,at(1) === 1);
      }
      case "path_symlink": {
        const destination = relative(view,at(0),at(1));
        if (typeof destination === "number") return destination;
        taskSync("fs.wasi.symlink",[...target(dir,name),destination]);
        return 0;
      }
      case "path_link":
      case "path_rename": {
        const otherFd = at(first + 2), otherRights = rights(otherFd);
        if (!otherRights) return BADF;
        if (!(otherRights.base & (op === "path_link" ? LINK_TARGET : RENAME_TARGET))) return NOTCAPABLE;
        const other = dirs.get(otherFd);
        if (!other) return BADF;
        // The host validates each endpoint beneath one checked preopen.
        // Neither descriptor can lend its directory rights to the other.
        if (!sameIdentity(dir.root ?? dir,other.root ?? other)) return NOTCAPABLE;
        const destination = relative(view,at(first + 3),at(first + 4));
        if (typeof destination === "number") return destination;
        const operands = [...target(dir,name),target(other,destination)];
        if (op === "path_link") taskSync("fs.wasi.link",[...operands,at(1) === 1]);
        else taskSync("fs.wasi.rename",operands);
        return 0;
      }
      case "path_open":
        return open(view,dir,current,name,at(1) === 1,at(4),args[5],args[6],at(7),at(8));
      case "path_readlink": {
        const dest = at(3), size = at(4), out = at(5);
        if (dest >= view.byteLength || dest + size > view.byteLength || out + 4 > view.byteLength) return OVERFLOW;
        const link = taskSync("fs.wasi.readlink",target(dir,name));
        const bytes = typeof link === "string" ? encoder.encode(link) : Buffer.from(link.unixBytes,"base64");
        if (bytes.length >= size) return 42; // uvwasi reserves the trailing NUL.
        new Uint8Array(view.buffer,dest,bytes.length).set(bytes);
        view.setUint8(dest + bytes.length,0);
        view.setUint32(out,bytes.length,true);
        return 0;
      }
      case "path_create_directory": taskSync("fs.wasi.mkdir",target(dir,name)); return 0;
      case "path_remove_directory": taskSync("fs.wasi.rmdir",target(dir,name)); return 0;
      case "path_unlink_file": taskSync("fs.wasi.unlink",target(dir,name)); return 0;
      default: return NOSYS;
    }
  }
  return {invoke,close,move};
}
