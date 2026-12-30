// Spec: docs/specs/node-compat.md. All file operations use the scoped fs adapter.
import {posix as path} from "node:path";
import {GLOBSTAR, Minimatch} from "minimatch";
import type {BigIntStats, Dirent, Stats} from "node:fs";

import {received} from "./argument-errors.ts";
import {numberInRange} from "./fs-metadata.ts";
import {invalidType} from "./module-errors.ts";

type Maybe<T> = T | Promise<T>;
type Copy = {recursive?: boolean; force?: boolean; errorOnExist?: boolean; mode?: number | null;
  preserveTimestamps?: boolean; dereference?: boolean; verbatimSymlinks?: boolean;
  filter?: (src: string, dest: string) => Maybe<boolean>};
type Glob = {cwd?: string | URL; followSymlinks?: boolean; exclude?: string[] | ((entry: string | Dirent) => boolean); withFileTypes?: boolean};
type CopyLink = (src: string, dest: string, dev: string, ino: string, verbatim: boolean) => Maybe<unknown>;
type IO = {
  linkIdentity(file: string): Maybe<BigIntStats>;
  follow(file: string): Maybe<BigIntStats | undefined>;
  copyLink: CopyLink;
  stat(file: string): Maybe<Stats | undefined>;
  statTarget?(file: string): Stats | undefined;
  realpath(file: string): Maybe<string | undefined>;
  list(dir: string): Maybe<Dirent[]>;
  mkdir(dir: string): Maybe<unknown>;
  unlink(file: string): Maybe<unknown>;
  times(file:string,stat:Stats | BigIntStats): Maybe<unknown>;
  chmod(file:string,mode:number): Maybe<unknown>;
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

function missingPath(error: unknown) {
  if ((error as NodeJS.ErrnoException)?.code==="ENOENT") return undefined;
  throw error;
}

function *checkCopyDirectory(io: IO, source: string, target: string, exists: boolean): Generator<unknown,void,unknown> {
  // A parent symlink can redirect an apparently disjoint destination
  // back into the source. Resolve the nearest existing ancestor before
  // mkdir, even when several levels still need to be created.
  const from=yield io.realpath(source);
  if (typeof from!=="string") throw failure("ENOENT",source);
  let parent=exists ? target : path.dirname(target);
  for (;;) {
    const actual=yield io.realpath(parent);
    if (typeof actual==="string") {
      if (actual===from || actual.startsWith(from.replace(/\/$/,"")+"/"))
        throw failure("ERR_FS_CP_EINVAL",target);
      return;
    }
    const next=path.dirname(parent);
    if (next===parent) throw failure("ENOENT",parent);
    parent=next;
  }
}

type CopyTask = {file: string; target: string;
  finish?: {source: BigIntStats; destination: BigIntStats; created: boolean}};

function sameDirectory(current: BigIntStats, original: BigIntStats) {
  return current.isDirectory() && original.isDirectory() &&
    current.dev===original.dev && current.ino===original.ino;
}

function *copy(io: IO, src: string,dest: string,opt: Copy): Generator<unknown,void,unknown> {
  const queue: CopyTask[]=[{file:src,target:dest}];
  while (queue.length) {
    const {file,target,finish}=queue.pop()!;
    if (finish) {
      // Child writes change the parent timestamps. A filter can also
      // replace either directory, so verify both before editing metadata.
      const source=(yield io.linkIdentity(file)) as BigIntStats;
      const current=(yield io.linkIdentity(target)) as BigIntStats;
      if (!sameDirectory(source,finish.source) || !sameDirectory(current,finish.destination))
        throw failure("EACCES",target);
      if (opt.preserveTimestamps) yield io.times(target,source);
      const mode=Number(current.mode & source.mode & 0o700n);
      if (finish.created && mode!==Number(current.mode & 0o700n)) yield io.chmod(target,mode);
      continue;
    }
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
      yield* checkCopyDirectory(io,file,target,!!existing);
      if (existing && opt.force===false && opt.errorOnExist) throw failure("ERR_FS_CP_EEXIST",target);
      if (!existing) yield io.mkdir(target);
      if (opt.preserveTimestamps || (!existing && (source.mode & 0o700)!==0o700)) {
        const original=(yield io.linkIdentity(file)) as BigIntStats;
        const destination=(yield io.linkIdentity(target)) as BigIntStats;
        if (!original.isDirectory() || !destination.isDirectory()) throw failure("EACCES",target);
        queue.push({file,target,finish:{source:original,destination,created:!existing}});
      }
      const entries=(yield io.list(file)) as Dirent[];
      for (const entry of entries.reverse()) {
        queue.push({file:path.join(file,entry.name),target:path.join(target,entry.name)});
      }
    } else {
      if (source.isSocket()) throw failure("ERR_FS_CP_SOCKET",target);
      if (source.isFIFO()) throw failure("ERR_FS_CP_FIFO_PIPE",target);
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

function stringPatterns(values: readonly unknown[], name: string) {
  const patterns: string[]=[];
  for (let i=0;i<values.length;i++) {
    const value=values[i];
    if (typeof value!=="string") throw invalidType(name+"["+i+"]","string",value);
    patterns.push(value);
  }
  return patterns;
}

function normalizeGlob(patterns: string | string[],opt: Glob={},name: (p: unknown) => string) {
  if (typeof opt!=="object" || opt===null || Array.isArray(opt)) throw invalidType("options","object",opt);
  const {exclude,cwd: root,followSymlinks,withFileTypes}=opt;
  const cwd=path.resolve(name(root??process.cwd()));
  if (followSymlinks!=null && typeof followSymlinks!=="boolean")
    throw invalidType("options.followSymlinks","boolean",followSymlinks);
  if (exclude!=null && !Array.isArray(exclude) && typeof exclude!=="function")
    throw invalid('The "options.exclude" property must be of type function or string[]. Received '+received(exclude));
  const compile=(expr: string)=>new Minimatch(expr,{
    platform:"linux",nonegate:true,nocomment:true,windowsPathsNoEscape:true,optimizationLevel:2,
  });
  const ignore=Array.isArray(exclude)?stringPatterns(exclude,"options.exclude")
    .map(expr=>compile(path.resolve(cwd,expr))):[];
  if (!Array.isArray(patterns) && typeof patterns!=="string") {
    if (typeof patterns==="object")
      throw invalid('The "patterns" argument must be an instance of Array. Received '+received(patterns));
    throw invalidType("patterns","string",patterns);
  }
  const include=(Array.isArray(patterns)?stringPatterns(patterns,"patterns"):[patterns])
    .map(expr=>compile(expr.replace(/^\.\//,"") || expr));
  return {cwd,include,ignore,exclude,withFileTypes,followSymlinks};
}

type Probe = Dirent[] | BigIntStats | Stats | undefined;
type EntryFactory = (stats: Stats | BigIntStats,parent: string,leaf: string) => Dirent;
type GlobStep = {read: Maybe<Probe>} | {match: string | Dirent};

function missingTarget(error: unknown) {
  const code=(error as NodeJS.ErrnoException)?.code;
  if (code==="ENOENT" || code==="ENOTDIR" || code==="ELOOP") return undefined;
  throw error;
}

function globProbe<T>(read: () => Maybe<T>): Maybe<T | undefined> {
  try {
    const value = read();
    return value instanceof Promise ? value.catch(missingTarget) : value;
  } catch (error) { return missingTarget(error); }
}

// Named path components need only lstat. Enumerating an unrelated large
// directory can otherwise exhaust the provider's bounded listing budget.
function literalChildren(prefix: string, rules: readonly Minimatch[]) {
  const consumed = prefix === "/" ? [""] : prefix ? prefix.split("/") : [];
  const names = new Set<string>();
  for (const rule of rules) {
    branches: for (const parts of rule.set) {
      for (let i = 0; i < consumed.length; i++) {
        const part = parts[i];
        if (part === undefined) continue branches;
        if (typeof part !== "string") return;
        if (part !== consumed[i]) continue branches;
      }
      const leaf = parts[consumed.length];
      if (leaf === undefined || leaf === "") continue;
      if (leaf === "." && parts.slice(consumed.length + 1).every(part => part === "")) continue;
      if (typeof leaf !== "string" || leaf === "." || leaf === "..") return;
      names.add(leaf);
    }
  }
  return names;
}

function *glob(io: IO,options: ReturnType<typeof normalizeGlob>,entryFrom: EntryFactory): Generator<GlobStep,void,Probe> {
  const {cwd,include,ignore,exclude,withFileTypes,followSymlinks}=options;
  // A brace expansion can contain relative, parent and absolute branches.
  // Keep their result spellings distinct. Every provider request still uses
  // the normalized absolute path under the application's virtual root.
  const starts = new Map<string, Set<Minimatch>>();
  for (const rule of include) {
    for (const parts of rule.set) {
      let up = 0;
      while (parts[up] === "..") ++up;
      const prefix = parts[0] === "" ? "/" : parts.slice(0, up).join("/");
      let group = starts.get(prefix);
      if (!group) {
        group = new Set();
        starts.set(prefix, group);
      }
      group.add(rule);
    }
  }
  const todo = [...starts].reverse().map(([prefix, group]) => ({
    prefix, ancestors: new Set<string>(), rules: [...group], root: true,
  }));
  while (todo.length) {
    const {prefix, ancestors, rules, root: starting} = todo.pop()!;
    const dir=path.resolve(cwd,prefix);
    // A pattern ending in /** can match the directory with a trailing slash
    // even when it doesn't suppress the directory entry itself.
    if (ignore.some(rule=>rule.match(dir)||rule.match(dir+"/"))) continue;
    if (starting) {
      const matchesRoot=rules.some(rule=>prefix ? rule.match(prefix) || rule.match(prefix+"/") : rule.set.some(parts=>
        (parts[0]===GLOBSTAR || parts[0]===".") && (parts.length===1 || (parts.length===2 && parts[1]===""))));
      if (matchesRoot) {
        const stat=yield {read:globProbe(() => io.stat(dir))};
        if (!stat || Array.isArray(stat) || (!stat.isDirectory() && !stat.isSymbolicLink())) continue;
        const root=withFileTypes ? entryFrom(stat,path.dirname(dir),path.basename(dir)) : prefix || ".";
        if (typeof exclude!=="function" || !exclude(root)) yield {match:root};
      }
    }
    let branch=ancestors;
    if (followSymlinks) {
      const target=yield {read:io.follow(dir)};
      if (!target || Array.isArray(target) || !target.isDirectory()) continue;
      // Only break cycles on this branch. A sibling alias of the same
      // directory must still yield matches under its own logical path.
      if (typeof target.dev!=="bigint" || typeof target.ino!=="bigint") throw failure("ENOTSUP",dir);
      const identity=String(target.dev)+":"+target.ino;
      if (ancestors.has(identity)) continue;
      branch=new Set(ancestors).add(identity);
    }
    const names = literalChildren(prefix, rules);
    let list: Dirent[];
    if (names) {
      list = [];
      for (const leaf of names) {
        const absolute = path.join(dir, leaf);
        if (ignore.some(rule => rule.match(absolute))) continue;
        const stat = yield {read: globProbe(() => io.stat(absolute))};
        if (stat && !Array.isArray(stat)) list.push(entryFrom(stat, dir, leaf));
      }
    } else {
      const entries = yield {read: globProbe(() => io.list(dir))};
      if (!Array.isArray(entries)) continue;
      list = entries;
    }
    for (const entry of list) {
      const candidate=path.join(prefix,entry.name);
      const absolute=path.resolve(cwd,candidate);
      if (typeof exclude==="function" && exclude(withFileTypes?entry:candidate)) continue;
      if (ignore.some(rule=>rule.match(absolute))) continue;
      let descend=false;
      let match: string | Dirent | undefined;
      let directory=entry.isDirectory();
      let pendingLink=followSymlinks && entry.isSymbolicLink();
      if (directory && ignore.some(rule => rule.match(absolute + "/"))) {
        // An excluded subtree never starts a trailing ** or directory-only
        // match. A separate direct pattern can still select its directory.
        const parts = candidate.split("/");
        const direct = rules.some(rule => rule.set.some(pattern => {
          const last = pattern.at(-1);
          return last !== GLOBSTAR && last !== "" && rule.matchOne(parts, pattern, false);
        }));
        if (direct) yield {match: withFileTypes ? entry : candidate};
        continue;
      }
      for (const rule of rules) {
        if (match===undefined) {
          if (rule.match(candidate)) match=withFileTypes?entry:candidate;
          else if ((directory || pendingLink) && rule.match(candidate+"/")) {
            // A trailing slash can only match a directory. Keep the link's
            // own Dirent in results even when its target is a directory.
            if (pendingLink) {
              const target=yield {read:io.follow(absolute)};
              directory=!!target && !Array.isArray(target) && target.isDirectory();
              pendingLink=false;
            }
            if (directory) match=withFileTypes?entry:candidate;
          }
        }
        if (!descend && (directory || pendingLink)) {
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
      if (descend) todo.push({prefix:candidate,ancestors:branch,rules,root:false});
      if (match!==undefined) yield {match};
    }
  }
}

export function tree(
  fs: typeof import("node:fs"), promises: typeof import("node:fs/promises"),
  name: (p: unknown) => string, links: {sync: CopyLink; async: CopyLink}, entryFrom: EntryFactory,
) {
  const sync: IO={
    linkIdentity:file=>fs.lstatSync(file,{bigint:true}),
    follow:file=>{
      try { return fs.statSync(file,{bigint:true}); }
      catch (error) { return missingTarget(error); }
    },
    copyLink:links.sync,
    times:(file,st)=>fs.utimesSync(file,st.atime,st.mtime),
    chmod:(file,mode)=>fs.chmodSync(file,mode),
    statTarget:file=>fs.statSync(file,{throwIfNoEntry:false}),
    realpath:file=>{
      try { return fs.realpathSync.native(file); }
      catch (error) { return missingPath(error); }
    },
    stat:file=>fs.lstatSync(file,{throwIfNoEntry:false}),
    list:dir=>fs.readdirSync(dir,{withFileTypes:true}),
    mkdir:dir=>fs.mkdirSync(dir,{recursive:true}),
    unlink:file=>fs.unlinkSync(file),
    copy:(src,dest,mode)=>fs.copyFileSync(src,dest,mode),
  };
  const asyncIO: IO={
    linkIdentity:file=>promises.lstat(file,{bigint:true}),
    follow:file=>promises.stat(file,{bigint:true}).catch(missingTarget),
    copyLink:links.async,
    times:(file,st)=>promises.utimes(file,st.atime,st.mtime),
    chmod:(file,mode)=>promises.chmod(file,mode),
    stat:file=>promises.lstat(file).catch(missingPath),
    realpath:file=>promises.realpath(file).catch(missingPath),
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
    const work=glob(sync,normalizeGlob(pattern,opt,name),entryFrom);
    const matches: (Dirent|string)[]=[];
    let step=work.next();
    while(!step.done) {
      if ("read" in step.value) {
        const value=step.value.read;
        if (value instanceof Promise) throw invalid("Expected synchronous filesystem operation");
        step=work.next(value);
      } else {
        matches.push(step.value.match);
        step=work.next();
      }
    }
    return matches;
  }
  async function *iterate(options: ReturnType<typeof normalizeGlob>) {
    const work=glob(asyncIO,options,entryFrom);
    let step=work.next();
    while(!step.done) {
      if ("read" in step.value) step=work.next(await step.value.read);
      else {
        yield step.value.match;
        step=work.next();
      }
    }
  }
  async function *globAsync(pattern: string|string[],opt?: Glob) {
    yield* iterate(normalizeGlob(pattern,opt,name));
  }
  async function collect(options: ReturnType<typeof normalizeGlob>) {
    const files=[];
    for await (const entry of iterate(options)) files.push(entry);
    return files;
  }
  function collectGlob(pattern: string|string[],opt?: Glob) {
    // fs.glob validates arguments synchronously before scheduling any I/O.
    const options=normalizeGlob(pattern,opt,name);
    return collect(options);
  }
  return {cp,cpSync,normalizeCopy,cpValidated,glob:globAsync,globSync,collectGlob};
}
