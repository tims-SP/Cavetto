// Spec: docs/specs/node-compat.md. All file operations use the scoped fs adapter.
import {Buffer} from "node:buffer";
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
type CopyLink = (src: Buffer, dest: Buffer, dev: string, ino: string, verbatim: boolean) => Maybe<unknown>;
type CopyFile = (src: Buffer, dest: Buffer, mode: number, source: BigIntStats,
  preserve: boolean, replace?: BigIntStats) => Maybe<void>;
type IO = {
  copyStat(file: Buffer, follow: boolean): Maybe<BigIntStats | undefined>;
  follow(file: string): Maybe<BigIntStats | undefined>;
  copyLink: CopyLink;
  stat(file: string): Maybe<Stats | undefined>;
  statTarget?(file: Buffer): BigIntStats | undefined;
  realpath(file: Buffer): Maybe<Buffer | undefined>;
  copyNames(dir: Buffer): Maybe<Buffer[]>;
  list(dir: string): Maybe<Dirent[]>;
  mkdir(dir: Buffer): Maybe<unknown>;
  times(file:Buffer,stat:Stats | BigIntStats): Maybe<unknown>;
  chmod(file:Buffer,mode:number): Maybe<unknown>;
  copy: CopyFile;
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

type CopyBranch = {
  source: BigIntStats; destination: BigIntStats;
  input: Buffer; output: Buffer; parent: CopyBranch | undefined;
};
type CopyTask = {
  file: string; target: string; inputPath: Buffer; outputPath: Buffer;
  parent?: CopyBranch | undefined; finish?: CopyBranch & {created: boolean};
};

// A native error may name the canonical path used for a particular lookup.
// Report the caller's spelling without changing errno, syscall or error type.
// This wrapper only handles provider calls, never user filter exceptions.
function copyAt<T>(file: string, run: () => Maybe<T>, target?: string): Maybe<T> {
  const rethrow=(error: unknown): never => {
    if (error instanceof Error && "path" in error && "code" in error) {
      const e=error as NodeJS.ErrnoException & {dest?: string};
      const from=e.path, to=e.dest;
      if (typeof from==="string") {
        const oldName=to===undefined ? "'"+from+"'" : "'"+from+"' -> '"+to+"'";
        const newName=target===undefined ? "'"+file+"'" : "'"+file+"' -> '"+target+"'";
        if (e.message.endsWith(oldName)) e.message=e.message.slice(0,-oldName.length)+newName;
        e.path=file;
        if (to!==undefined && target!==undefined) e.dest=target;
      }
    }
    throw error;
  };
  try {
    const result=run();
    return result instanceof Promise ? result.catch(rethrow) : result;
  } catch (error) { return rethrow(error); }
}

// Use one code unit per byte for POSIX path arithmetic. Only the filter
// and errors see UTF-8 display names. The provider always receives bytes.
function copyParent(file: Buffer) {
  return Buffer.from(path.dirname(file.toString("latin1")), "latin1");
}

function copyChild(dir: Buffer, leaf: Buffer) {
  return Buffer.from(path.join(dir.toString("latin1"), leaf.toString("latin1")), "latin1");
}

function within(root: Buffer, child: Buffer) {
  const base=path.resolve(root.toString("latin1"));
  const target=path.resolve(child.toString("latin1"));
  return target===base || target.startsWith(base.replace(/\/$/,"")+"/");
}

// A symlink in a missing destination's parent chain can redirect it into
// the source. Resolve the nearest existing ancestor before creating anything.
function *copyDirectoryTarget(
  io: IO, target: Buffer, exists: boolean, label: string,
): Generator<unknown,Buffer,unknown> {
  let parent=exists ? target : copyParent(target);
  for (;;) {
    const actual=yield copyAt(label,()=>io.realpath(parent));
    if (Buffer.isBuffer(actual)) {
      const expected=(yield copyAt(label,()=>io.copyStat(parent,true))) as BigIntStats | undefined;
      const resolved=(yield copyAt(label,()=>io.copyStat(actual,false))) as BigIntStats | undefined;
      if (!expected?.isDirectory() || !identical(resolved,expected)) throw failure("EACCES",label);
      const rest=path.relative(parent.toString("latin1"),target.toString("latin1"));
      return copyChild(actual,Buffer.from(rest,"latin1"));
    }
    const next=copyParent(parent);
    if (next.equals(parent)) throw failure("ENOENT",label);
    parent=next;
  }
}

function identical(current: BigIntStats | undefined, original: BigIntStats) {
  return current!==undefined && current.dev===original.dev && current.ino===original.ino;
}

// A resolved path is still a virtual app path. Before using it, check the
// exact identity returned by stat, including inodes larger than 2^53.
function *copyReferent(
  io: IO, file: Buffer, expected: BigIntStats, label: string,
): Generator<unknown,Buffer,unknown> {
  const resolved=yield copyAt(label,()=>io.realpath(file));
  if (!Buffer.isBuffer(resolved)) throw failure("ENOENT",label);
  const actual=(yield copyAt(label,()=>io.copyStat(resolved,false))) as BigIntStats | undefined;
  if (!identical(actual,expected)) throw failure("EACCES",label);
  return resolved;
}

function *copy(io: IO, root: CopyTask, opt: Copy): Generator<unknown,void,unknown> {
  const queue: CopyTask[]=[root];
  while (queue.length) {
    const {file,target,inputPath,outputPath,parent:directory,finish}=queue.pop()!;
    const parent=opt.dereference ? directory : undefined;
    if (finish) {
      // Child writes change the parent timestamps. A filter can also
      // replace either directory, so verify both before editing metadata.
      const source=(yield copyAt(file,()=>io.copyStat(finish.input,false))) as BigIntStats | undefined;
      const current=(yield copyAt(target,()=>io.copyStat(finish.output,false))) as BigIntStats | undefined;
      if (!source?.isDirectory() || !current?.isDirectory() ||
          !identical(source,finish.source) || !identical(current,finish.destination))
        throw failure("EACCES",target);
      if (opt.preserveTimestamps) yield copyAt(target,()=>io.times(finish.output,source));
      const mode=Number(current.mode & source.mode & 0o700n);
      if (finish.created && mode!==Number(current.mode & 0o700n)) yield copyAt(target,()=>io.chmod(finish.output,mode));
      continue;
    }
    if (opt.filter && !(yield opt.filter(file,target))) continue;
    // A filter can replace either directory even without dereference.
    // Recheck the routes this child will actually use, not just a cached
    // canonical name which may no longer be reached through that route.
    if (directory && opt.filter) {
      const sourceDir=(yield copyAt(file,()=>io.copyStat(copyParent(inputPath),false))) as BigIntStats | undefined;
      const destDir=(yield copyAt(target,()=>io.copyStat(copyParent(outputPath),false))) as BigIntStats | undefined;
      if (!sourceDir?.isDirectory() || !identical(sourceDir,directory.source)) throw failure("EACCES",file);
      if (!destDir?.isDirectory() || !identical(destDir,directory.destination)) throw failure("EACCES",target);
    }
    const entry=(yield copyAt(file,()=>io.copyStat(inputPath,false))) as BigIntStats | undefined;
    if (!entry) throw failure("ENOENT",file);
    if (entry.isSymbolicLink() && opt.dereference && process.platform!=="linux")
      throw failure("ENOTSUP",file);
    const source=entry.isSymbolicLink() && opt.dereference
      ? (yield copyAt(file,()=>io.copyStat(inputPath,true))) as BigIntStats | undefined : entry;
    if (!source) throw failure("ENOENT",file);
    if (process.platform==="linux" && target==="") throw failure("ENOENT",target);
    if (!source.isDirectory() && within(inputPath,outputPath)) throw failure("ERR_FS_CP_EINVAL",target);
    if (source.isSymbolicLink()) {
      // The provider pins both parents and the link before creating any
      // destination. Do not run mkdir, stat of the referent, or unlink here.
      yield copyAt(file,()=>io.copyLink(inputPath,outputPath,String(source.dev),String(source.ino),
        opt.verbatimSymlinks===true),target);
      continue;
    }
    const destEntry=(yield copyAt(target,()=>io.copyStat(outputPath,false))) as BigIntStats | undefined;
    if (opt.dereference && destEntry?.isSymbolicLink() && process.platform!=="linux")
      throw failure("ENOTSUP",target);
    const existing=opt.dereference && destEntry?.isSymbolicLink()
      ? (yield copyAt(target,()=>io.copyStat(outputPath,true))) as BigIntStats | undefined : destEntry;
    if (destEntry && !existing) throw failure("ENOTSUP",target);
    if (identical(existing,source)) throw failure("ERR_FS_CP_EINVAL",target);
    if (source.isDirectory()) {
      if (destEntry?.isSymbolicLink() && !opt.dereference) throw failure("ENOTSUP",target);
      if (existing && !existing.isDirectory()) throw failure("ERR_FS_CP_DIR_TO_NON_DIR",target);
      if (within(inputPath,outputPath)) throw failure("ERR_FS_CP_EINVAL",target);
      if (!opt.recursive) throw failure("ERR_FS_EISDIR",file);
      // The chain is per traversal branch. Sibling aliases are independent,
      // but a link back to a source ancestor would otherwise expand forever.
      for (let ancestor: CopyBranch | undefined=parent; ancestor; ancestor=ancestor.parent) {
        if (identical(source,ancestor.source)) throw failure("ELOOP",file);
        if (identical(source,ancestor.destination) || identical(existing,ancestor.source) ||
            identical(existing,ancestor.destination)) throw failure("ERR_FS_CP_EINVAL",target);
      }
      const input=yield* copyReferent(io,inputPath,source,file);
      const output=yield* copyDirectoryTarget(io,outputPath,!!existing,target);
      if (within(input,output) || (opt.dereference && within(output,input)))
        throw failure("ERR_FS_CP_EINVAL",target);
      for (let ancestor: CopyBranch | undefined=parent; ancestor; ancestor=ancestor.parent) {
        if (within(ancestor.input,output) || within(ancestor.output,input))
          throw failure("ERR_FS_CP_EINVAL",target);
      }
      if (existing && opt.force===false && opt.errorOnExist) throw failure("ERR_FS_CP_EEXIST",target);
      if (!existing) yield copyAt(target,()=>io.mkdir(output));
      const destination=(yield copyAt(target,()=>io.copyStat(output,false))) as BigIntStats | undefined;
      if (!destination?.isDirectory() || (existing && !identical(destination,existing)))
        throw failure("EACCES",target);
      const branch: CopyBranch={input,output,source,destination,parent};
      if (opt.preserveTimestamps || (!existing && (source.mode & 0o700n)!==0o700n)) {
        queue.push({file,target,inputPath,outputPath,finish:{...branch,created:!existing}});
      }
      const names=(yield copyAt(file,()=>io.copyNames(input))) as Buffer[];
      for (const leaf of names.reverse()) {
        const display=leaf.toString();
        queue.push({file:path.join(file,display),target:path.join(target,display),
          inputPath:copyChild(opt.dereference ? input : inputPath,leaf),
          outputPath:copyChild(opt.dereference ? output : outputPath,leaf),
          parent:branch});
      }
    } else {
      if (source.isSocket()) throw failure("ERR_FS_CP_SOCKET",target);
      if (source.isFIFO()) throw failure("ERR_FS_CP_FIFO_PIPE",target);
      if (!source.isFile()) throw failure("ENOTSUP",file);
      if (existing?.isDirectory()) throw failure("ERR_FS_CP_NON_DIR_TO_DIR",target);
      if (existing?.isSymbolicLink() && io.statTarget) {
        const referred=(yield copyAt(target,()=>io.statTarget!(outputPath))) as BigIntStats | undefined;
        if (identical(referred,source)) throw failure("ERR_FS_CP_EINVAL",target);
      }
      if (existing && opt.force===false) {
        if (opt.errorOnExist) throw failure("ERR_FS_CP_EEXIST",target);
        continue;
      }
      const input=entry.isSymbolicLink() ? yield* copyReferent(io,inputPath,source,file) : inputPath;
      for (let ancestor: CopyBranch | undefined=parent; ancestor; ancestor=ancestor.parent) {
        if (within(ancestor.output,input)) throw failure("ERR_FS_CP_EINVAL",target);
      }
      if (!existing) yield copyAt(target,()=>io.mkdir(copyParent(outputPath)));
      // cp replaces the directory entry. In particular, truncating a file
      // in place would also change every hard link to its old inode.
      const replace=destEntry?.isSymbolicLink() || (process.platform==="linux" && destEntry?.isFile())
        ? destEntry : undefined;
      const mode=(opt.mode ?? 0) | (!destEntry && process.platform==="linux" ? 1 : 0);
      const preserve=opt.preserveTimestamps===true;
      yield copyAt(file,()=>io.copy(input,outputPath,mode,source,preserve,replace),target);
      // Linux applies timestamps to the staged file before publishing it.
      if (preserve && !(replace && process.platform==="linux"))
        yield copyAt(target,()=>io.times(outputPath,source));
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
    .map(compile);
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

type GlobParts = Minimatch["set"][number];
type GlobBranch = {parts: GlobParts; indexes: Set<number>};

// Named path components need only lstat. Enumerating an unrelated large
// directory can otherwise exhaust the provider's bounded listing budget.
function literalChildren(rules: readonly GlobBranch[]) {
  const names = new Set<string>();
  for (const {parts, indexes} of rules) {
    for (const index of indexes) {
      const leaf = parts[index];
      if (leaf === undefined || leaf === "") continue;
      if (typeof leaf !== "string" || leaf === "." || leaf === "..") return;
      names.add(leaf);
    }
  }
  return names;
}

function matchesDirectory({parts, indexes}: GlobBranch) {
  for (let index of indexes) {
    while (parts[index] === GLOBSTAR) ++index;
    if (index === parts.length || (index === parts.length - 1 && parts[index] === "")) return true;
  }
  return false;
}

function matchesName(part: GlobParts[number] | undefined, name: string) {
  return typeof part === "string" ? name === part : typeof part === "object" && part.test(name);
}

// Each expansion keeps its own active positions. A basename exclusion only
// rejects the ** consuming this name. Other patterns can still match it, but
// cannot revive a discarded expansion by descending into the same directory.
function advanceGlob(rule: GlobBranch, leaf: string, directory: boolean, excludeName?: () => boolean) {
  const {parts, indexes} = rule;
  const next = new Set<number>();
  let direct = false;
  for (const index of indexes) {
    const part = parts[index];
    if (part === GLOBSTAR) {
      let after = index + 1;
      while (parts[after] === GLOBSTAR) ++after;
      const hit = matchesName(parts[after], leaf);
      if ((leaf.startsWith(".") && !hit) || excludeName?.()) continue;
      if (directory) next.add(index);
      else if (after === parts.length) direct = true;
      if (hit) {
        if (after === parts.length - 1) direct = true;
        else if (directory) next.add(after + 1);
        if (directory) next.add(after);
      }
    } else if (matchesName(part, leaf)) {
      if (index === parts.length - 1) direct = true;
      else if (directory) next.add(index + 1);
    }
  }
  return {direct, next};
}

function *glob(io: IO,options: ReturnType<typeof normalizeGlob>,entryFrom: EntryFactory): Generator<GlobStep,void,Probe> {
  const {cwd,include,ignore,exclude,withFileTypes,followSymlinks}=options;
  // A brace expansion can contain relative, parent and absolute branches.
  // Keep their result spellings distinct. Every provider request still uses
  // the normalized absolute path under the application's virtual root.
  const starts = new Map<string, GlobBranch[]>();
  for (const rule of include) {
    branches: for (const parts of rule.set) {
      const base = parts[0] === "" ? "/" : parts[0] === "." ? "." : undefined;
      const offset = base ? 1 : 0;
      let first = offset;
      while (parts[first] === "..") ++first;
      const prefix = base === "/" ? "/" : parts.slice(offset, first).join("/");
      // The first queued spelling is observable. "./file" visits "." even
      // when a sibling pattern starts directly at "file". A leading parent
      // uses "../", while subsequent parents are joined to the prior path.
      if (first && typeof exclude === "function") {
        let queued: string = base ?? "../";
        for (let level = 0; level < first; ++level) {
          if (level) queued = path.join(queued, "..");
          if (!withFileTypes) {
            if (exclude(queued)) continue branches;
            continue;
          }
          const absolute = path.resolve(cwd, queued);
          const stat = yield {read: globProbe(() => io.stat(absolute))};
          if (!stat || Array.isArray(stat) ||
              exclude(entryFrom(stat, path.dirname(absolute), path.basename(absolute)))) continue branches;
        }
      }
      let group = starts.get(prefix);
      if (!group) {
        group = [];
        starts.set(prefix, group);
      }
      group.push({parts, indexes: new Set([first])});
    }
  }
  const todo = [...starts].reverse().map(([prefix, rules]) => ({
    prefix, ancestors: new Set<string>(), rules, root: true,
  }));
  while (todo.length) {
    const {prefix, ancestors, rules, root: starting} = todo.pop()!;
    const dir=path.resolve(cwd,prefix);
    if (ignore.some(rule=>rule.match(dir)||rule.match(dir+"/"))) continue;
    if (starting && rules.some(matchesDirectory)) {
      const stat = yield {read: globProbe(() => io.stat(dir))};
      if (!stat || Array.isArray(stat) || (!stat.isDirectory() && !stat.isSymbolicLink())) continue;
      const root = withFileTypes ? entryFrom(stat, path.dirname(dir), path.basename(dir)) : prefix || ".";
      yield {match: root};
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
    const names = literalChildren(rules);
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
      const leaf = entry.name;
      const candidate = path.join(prefix, leaf);
      const absolute = path.resolve(cwd, candidate);
      if (ignore.some(rule => rule.match(absolute))) continue;
      let directory = entry.isDirectory();
      if (followSymlinks && entry.isSymbolicLink()) {
        const target = yield {read: io.follow(absolute)};
        directory = !!target && !Array.isArray(target) && target.isDirectory();
      }
      const excludeName = typeof exclude === "function" ? () => exclude(withFileTypes ? entry : leaf) : undefined;
      const prune = directory && ignore.some(rule => rule.match(absolute + "/"));
      const children: GlobBranch[] = [];
      let match = false;
      for (const rule of rules) {
        const {direct, next} = advanceGlob(rule, leaf, directory, excludeName);
        if (direct) match = true;
        if (!next.size || prune) continue;
        // Enqueuing a directory is a separate path-based callback, even
        // for a non-globstar branch. Direct matches need no such descent.
        if (typeof exclude === "function" && exclude(withFileTypes ? entry : candidate)) continue;
        const child = {parts: rule.parts, indexes: next};
        if (matchesDirectory(child)) match = true;
        if (![...next].every(index => rule.parts[index] === "")) children.push(child);
      }
      if (children.length) todo.push({prefix: candidate, ancestors: branch, rules: children, root: false});
      if (match) yield {match: withFileTypes ? entry : candidate};
    }
  }
}

export function tree(
  fs: typeof import("node:fs"), promises: typeof import("node:fs/promises"),
  name: (p: unknown) => string,
  copies: {
    paths:(src:unknown,dest:unknown)=>{file:string; target:string; inputPath:string|Buffer; outputPath:string|Buffer};
    sync:CopyLink; async:CopyLink; syncFile:CopyFile; asyncFile:CopyFile;
  },
  entryFrom: EntryFactory,
) {
  const sync: IO={
    copyStat:(file,follow)=>follow
      ? fs.statSync(file,{bigint:true,throwIfNoEntry:false})
      : fs.lstatSync(file,{bigint:true,throwIfNoEntry:false}),
    follow:file=>{
      try { return fs.statSync(file,{bigint:true}); }
      catch (error) { return missingTarget(error); }
    },
    copyLink:copies.sync,
    times:(file,st)=>fs.utimesSync(file,st.atime,st.mtime),
    chmod:(file,mode)=>fs.chmodSync(file,mode),
    statTarget:file=>fs.statSync(file,{bigint:true,throwIfNoEntry:false}),
    realpath:file=>{
      try { return fs.realpathSync.native(file,{encoding:"buffer"}); }
      catch (error) { return missingPath(error); }
    },
    stat:file=>fs.lstatSync(file,{throwIfNoEntry:false}),
    copyNames:dir=>fs.readdirSync(dir,{encoding:"buffer"}),
    list:dir=>fs.readdirSync(dir,{withFileTypes:true}),
    mkdir:dir=>fs.mkdirSync(dir,{recursive:true}),
    copy:copies.syncFile,
  };
  const asyncIO: IO={
    copyStat:(file,follow)=>follow
      ? promises.stat(file,{bigint:true}).catch(missingPath)
      : promises.lstat(file,{bigint:true}).catch(missingPath),
    follow:file=>promises.stat(file,{bigint:true}).catch(missingTarget),
    copyLink:copies.async,
    times:(file,st)=>promises.utimes(file,st.atime,st.mtime),
    chmod:(file,mode)=>promises.chmod(file,mode),
    stat:file=>promises.lstat(file).catch(missingPath),
    realpath:file=>promises.realpath(file,{encoding:"buffer"}).catch(missingPath),
    copyNames:dir=>promises.readdir(dir,{encoding:"buffer"}),
    list:dir=>promises.readdir(dir,{withFileTypes:true}),
    mkdir:dir=>promises.mkdir(dir,{recursive:true}),
    copy:copies.asyncFile,
  };
  function copyRoot(src: unknown,dest: unknown): CopyTask {
    // Filters see the original names. All traversal and containment checks
    // use the same virtual roots, even if a filter changes the working dir.
    const {file,target,inputPath,outputPath}=copies.paths(src,dest);
    return {file,target,
      inputPath:typeof inputPath==="string" ? Buffer.from(inputPath) : inputPath,
      outputPath:typeof outputPath==="string" ? Buffer.from(outputPath) : outputPath};
  }
  function cpSync(src: unknown,dest: unknown,opt: Copy={}) {
    const options=normalizeCopy(opt);
    const work=copy(sync,copyRoot(src,dest),options);
    let step=work.next();
    while(!step.done) {
      if (step.value instanceof Promise) throw Object.assign(new TypeError("Synchronous filter returned a Promise"),{code:"ERR_INVALID_RETURN_VALUE"});
      step=work.next(step.value);
    }
  }
  async function cp(src: unknown,dest: unknown,opt: Copy={}) {
    return cpValidated(src,dest,normalizeCopy(opt));
  }
  function cpValidated(src: unknown,dest: unknown,opt: Copy) {
    return completeCopy(copy(asyncIO,copyRoot(src,dest),opt));
  }
  async function completeCopy(work: ReturnType<typeof copy>) {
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
