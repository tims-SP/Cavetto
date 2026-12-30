// Spec: docs/specs/node-compat.md
// WASI preview1 operates on guest descriptor numbers. Only the native
// filesystem provider resolves a relative path against a checked directory.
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
const WRITE_ACCESS = 1n | 64n | 256n | (1n << 22n);
const pathSignatures: Record<string,readonly [bigint,number]> = {
  path_create_directory: [1n << 9n,3], path_open: [OPEN,9], path_readlink: [READLINK,6],
  path_filestat_get: [STAT,5], path_remove_directory: [1n << 25n,3], path_unlink_file: [1n << 26n,3],
};
export const pathNames = Object.keys(pathSignatures);
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", {fatal:true, ignoreBOM:true});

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

export function directoryEntries(dir: Directory) {
  return taskSync("fs.wasi.readdir",target(dir,"."));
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

export function directoryStat(view: DataView, dir: Directory, out: number, name=".", follow=true) {
  if (out + 64 > view.byteLength) return OVERFLOW;
  const metadata = taskSync("fs.wasi.stat",[...target(dir,name),follow]);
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
    if (flags > 15 || fdflags > 31 || typeof base !== "bigint" || typeof inheriting !== "bigint" ||
        base < 0n || inheriting < 0n || base > 0xffffffffffffffffn || inheriting > 0xffffffffffffffffn) return INVAL;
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
    const [needed,arity] = pathSignatures[op]!;
    if (args.length !== arity) return INVAL;
    for (let i=0;i<arity;i++) {
      if (op === "path_open" && (i === 5 || i === 6)) continue;
      const value = args[i];
      if (typeof value !== "number" || !Number.isInteger(value) || value < -0x80000000 || value > 0xffffffff) return INVAL;
    }
    const at = (i:number)=>Number(args[i]) >>> 0;
    const fd = at(0), current = rights(fd);
    if (!current) return BADF;
    if (!(current.base & needed)) return NOTCAPABLE;
    const dir = dirs.get(fd);
    if (!dir) return BADF;
    const lookup = op === "path_open" || op === "path_filestat_get";
    if (lookup && at(1) > 1) return INVAL;
    const name = relative(view,lookup ? at(2) : at(1),lookup ? at(3) : at(2));
    if (typeof name === "number") return name;
    switch (op) {
      case "path_filestat_get":
        return directoryStat(view,dir,at(4),name,at(1) === 1);
      case "path_open":
        return open(view,dir,current,name,at(1) === 1,at(4),args[5],args[6],at(7),at(8));
      case "path_readlink": {
        const dest = at(3), size = at(4), out = at(5);
        if (dest >= view.byteLength || dest + size > view.byteLength || out + 4 > view.byteLength) return OVERFLOW;
        const bytes = encoder.encode(taskSync("fs.wasi.readlink",target(dir,name)));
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
