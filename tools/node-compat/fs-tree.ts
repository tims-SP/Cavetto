// Spec: docs/specs/node-compat.md. All file operations use the scoped fs adapter.
import {posix as path} from "node:path";
import {GLOBSTAR, Minimatch} from "minimatch";
import type {BigIntStats, Dirent, Stats} from "node:fs";

import {received} from "./argument-errors.ts";
import {numberInRange} from "./fs-metadata.ts";

type Maybe<T> = T | Promise<T>;
type Copy = {recursive?: boolean; force?: boolean; errorOnExist?: boolean; mode?: number | null;
  preserveTimestamps?: boolean; dereference?: boolean; verbatimSymlinks?: boolean;
  filter?: (src: string, dest: string) => Maybe<boolean>};
type Glob = {cwd?: string | URL; exclude?: string[] | ((entry: string | Dirent) => boolean); withFileTypes?: boolean};
type CopyLink = (src: string, dest: string, dev: string, ino: string, verbatim: boolean) => Maybe<unknown>;
type IO = {
  linkIdentity(file: string): Maybe<BigIntStats>;
  copyLink: CopyLink;
  stat(file: string): Maybe<Stats | undefined>;
  statTarget?(file: string): Stats | undefined;
  list(dir: string): Maybe<Dirent[]>;
  mkdir(dir: string): Maybe<unknown>;
  unlink(file: string): Maybe<unknown>;
  times(file:string,stat:Stats): Maybe<unknown>;
  copy(src: string,dest: string,mode: number): Maybe<unknown>;
};
function failure(code: string, file: string) {
  return Object.assign(new Error(code+": "+file), {code,path:file});
}
function invalid(message: string) { return Object.assign(new TypeError(message),{code:"ERR_INVALID_ARG_TYPE"}); }

function copyMode(value: unknown): number | null {
  if (value===null || value===undefined) return null;
  return numberInRange(value,"mode",7);
}
function normalizeCopy(opt: Copy = {}): Copy {
  if (typeof opt!=="object" || opt===null || Array.isArray(opt)) {
    throw invalid('The "options" argument must be of type object. Received '+received(opt));
  }
  const o = {...opt};
  for (const key of ["dereference","errorOnExist","force","preserveTimestamps","recursive","verbatimSymlinks"] as const) {
    if (Object.hasOwn(o,key) && typeof o[key]!=="boolean") {
      throw invalid('The "options.'+key+'" property must be of type boolean. Received '+received(o[key]));
    }
  }
  if (o.filter!==undefined && typeof o.filter!=="function") {
    throw invalid('The "options.filter" property must be of type function. Received '+received(o.filter));
  }
  o.mode=copyMode(o.mode);
  if (o.dereference && o.verbatimSymlinks) {
    throw Object.assign(new TypeError('Option "dereference" cannot be used in combination with option "verbatimSymlinks"'),
      {code:"ERR_INCOMPATIBLE_OPTION_PAIR"});
  }
  return o;
}

function *copy(io: IO, src: string,dest: string,opt: Copy): Generator<unknown,void,unknown> {
  const queue: [string,string][]=[[src,dest]];
  while (queue.length) {
    const [file,target]=queue.pop()!;
    if (opt.filter && !(yield opt.filter(file,target))) continue;
    const from=path.resolve(file), to=path.resolve(target);
    if (from===to || to.startsWith(from.replace(/\/$/,"")+"/")) {
      throw failure("ERR_FS_CP_EINVAL",target);
    }
    const source=(yield io.stat(file)) as Stats | undefined;
    if (!source) throw failure("ENOENT",file);
    if (source.isSymbolicLink()) {
      if (opt.dereference) throw failure("ENOTSUP",file);
      // Preserve exact device/inode identities even on filesystems where
      // lstat's default numeric representation cannot hold the full inode.
      const identity = Number.isSafeInteger(source.dev) && Number.isSafeInteger(source.ino)
        ? source : (yield io.linkIdentity(file)) as BigIntStats;
      if (!identity.isSymbolicLink() || Number(identity.dev) !== source.dev || Number(identity.ino) !== source.ino) {
        throw failure("EACCES",file);
      }
      // The provider pins both parents and the link before creating any
      // destination. Do not run mkdir, stat of the referent, or unlink here.
      yield io.copyLink(file, target, String(identity.dev), String(identity.ino), opt.verbatimSymlinks === true);
      continue;
    }
    const existing=(yield io.stat(target)) as Stats | undefined;
    if (existing?.isSymbolicLink() && (!source.isFile() || opt.dereference===true)) {
      throw failure("ENOTSUP",file);
    }
    if (source.isDirectory()) {
      if (!opt.recursive) throw failure("ERR_FS_EISDIR",file);
      if (existing && !existing.isDirectory()) throw failure("ERR_FS_CP_DIR_TO_NON_DIR",target);
      if (!existing) yield io.mkdir(target);
      const entries=(yield io.list(file)) as Dirent[];
      for (const entry of entries.reverse()) {
        queue.push([path.join(file,entry.name),path.join(target,entry.name)]);
      }
    } else {
      if (!source.isFile()) throw failure("ENOTSUP",file);
      if (existing?.isDirectory()) throw failure("ERR_FS_CP_NON_DIR_TO_DIR",target);
      if (existing?.isFile() && existing.dev && existing.ino &&
          existing.dev===source.dev && existing.ino===source.ino) {
        if (Number.isSafeInteger(source.dev) && Number.isSafeInteger(source.ino)) {
          throw failure("ERR_FS_CP_EINVAL",target);
        }
        const srcIdentity=(yield io.linkIdentity(file)) as BigIntStats;
        const destIdentity=(yield io.linkIdentity(target)) as BigIntStats;
        if (destIdentity.dev && destIdentity.ino && destIdentity.dev===srcIdentity.dev &&
            destIdentity.ino===srcIdentity.ino) {
          throw failure("ERR_FS_CP_EINVAL",target);
        }
      }
      if (existing?.isSymbolicLink() && io.statTarget) {
        const referent=io.statTarget(target);
        if (referent && referent.dev===source.dev && referent.ino===source.ino) {
          throw failure("ERR_FS_CP_EINVAL",target);
        }
      }
      if (existing && opt.force===false) {
        if (opt.errorOnExist) throw failure("ERR_FS_CP_EEXIST",target);
        continue;
      }
      if (!existing) yield io.mkdir(path.dirname(target));
      const mode=opt.mode ?? 0;
      // The scoped adapter rejects COPYFILE_FICLONE_FORCE before opening the destination.
      if (existing?.isSymbolicLink() && (mode & 4)===0) yield io.unlink(target);
      yield io.copy(file,target,mode);
      if (opt.preserveTimestamps) yield io.times(target,source);
    }
  }
}

function *glob(io: IO,patterns: string | string[],cwd: string,opt: Glob): Generator<Maybe<Dirent[]> | {match: string | Dirent},void,Dirent[]> {
  const compile=(expr: string)=>{
    if (typeof expr!=="string") throw invalid("pattern must be a string or an array of strings");
    return new Minimatch(expr.replace(/^\.\//,""),{platform:"linux",nonegate:true,nocomment:true});
  };
  const include=(Array.isArray(patterns)?patterns:[patterns]).map(compile);
  const exclude=Array.isArray(opt.exclude)?opt.exclude.map(compile):[];
  const todo=[""];
  while (todo.length) {
    const prefix=todo.pop()!;
    const list=yield io.list(path.join(cwd,prefix));
    for (const entry of list) {
      const relative=path.join(prefix,entry.name);
      const absolute=path.resolve(cwd,relative);
      const file=opt.withFileTypes ? entry : relative;
      if (typeof opt.exclude==="function" && opt.exclude(file)) continue;
      if (exclude.some(rule=>rule.match(relative)||rule.match(absolute))) continue;
      let descend=false;
      let match: string | Dirent | undefined;
      for (const rule of include) {
        const candidate=rule.pattern.startsWith("/")?absolute:relative;
        if (match===undefined && rule.match(candidate)) {
          match=opt.withFileTypes?entry:candidate;
        }
        if (!descend && entry.isDirectory()) {
          const parts=candidate.split("/");
          descend=rule.set.some(branch=>{
            let end=branch.length;
            while (end>0 && branch[end-1]==="") end--;
            if (end===0) return false;
            if (branch[end-1]!==GLOBSTAR) end--;
            return end>0 && rule.matchOne(parts,branch.slice(0,end),true);
          });
        }
      }
      if (descend && !entry.isSymbolicLink()) todo.push(relative);
      if (match!==undefined) yield {match};
    }
  }
}

export function tree(
  fs: typeof import("node:fs"), promises: typeof import("node:fs/promises"),
  name: (p: unknown) => string, links: {sync: CopyLink; async: CopyLink},
) {
  const sync: IO={
    linkIdentity:file=>fs.lstatSync(file,{bigint:true}),
    copyLink:links.sync,
    times:(file,st)=>fs.utimesSync(file,st.atime,st.mtime),
    statTarget:file=>fs.statSync(file,{throwIfNoEntry:false}),
    stat:file=>fs.lstatSync(file,{throwIfNoEntry:false}),
    list:dir=>fs.readdirSync(dir,{withFileTypes:true}),
    mkdir:dir=>fs.mkdirSync(dir,{recursive:true}),
    unlink:file=>fs.unlinkSync(file),
    copy:(src,dest,mode)=>fs.copyFileSync(src,dest,mode),
  };
  const asyncIO: IO={
    linkIdentity:file=>promises.lstat(file,{bigint:true}),
    copyLink:links.async,
    times:(file,st)=>promises.utimes(file,st.atime,st.mtime),
    stat:async file=>{
      try { return await promises.lstat(file); }
      catch(e) { if ((e as NodeJS.ErrnoException).code==="ENOENT") return undefined; throw e; }
    },
    list:dir=>promises.readdir(dir,{withFileTypes:true}),
    mkdir:dir=>promises.mkdir(dir,{recursive:true}),
    unlink:file=>promises.unlink(file),
    copy:(src,dest,mode)=>promises.copyFile(src,dest,mode),
  };
  function cpSync(src: unknown,dest: unknown,opt: Copy={}) {
    const work=copy(sync,name(src),name(dest),normalizeCopy(opt));
    let step=work.next();
    while(!step.done) {
      if (step.value instanceof Promise) throw Object.assign(new TypeError("Synchronous filter returned a Promise"),{code:"ERR_INVALID_RETURN_VALUE"});
      step=work.next(step.value);
    }
  }
  async function cp(src: unknown,dest: unknown,opt: Copy={}) {
    return cpValidated(src,dest,normalizeCopy(opt));
  }
  async function cpValidated(src: unknown,dest: unknown,opt: Copy) {
    const work=copy(asyncIO,name(src),name(dest),opt);
    let step=work.next();
    while(!step.done) step=work.next(await step.value);
  }
  function globSync(pattern: string|string[],opt: Glob={}) {
    const work=glob(sync,pattern,name(opt.cwd??process.cwd()),opt);
    const matches: (Dirent|string)[]=[];
    let step=work.next();
    while(!step.done) {
      if (step.value instanceof Promise) throw invalid("Expected synchronous readdir");
      if (Array.isArray(step.value)) step=work.next(step.value);
      else {
        matches.push(step.value.match);
        step=work.next();
      }
    }
    return matches;
  }
  async function *iterate(pattern: string|string[],opt: Glob={}) {
    const work=glob(asyncIO,pattern,name(opt.cwd??process.cwd()),opt);
    let step=work.next();
    while(!step.done) {
      const value=await step.value;
      if (Array.isArray(value)) step=work.next(value);
      else {
        yield value.match;
        step=work.next();
      }
    }
  }
  return {cp,cpSync,normalizeCopy,cpValidated,glob:iterate,globSync};
}
