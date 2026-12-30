// Spec: docs/specs/node-compat.md
// JavaScript is bundled ahead of time. Synchronous hooks can redirect a
// request to a registered builtin or supply JSON data.
import {mainEntry} from "./module-main.ts";
import {commonJSConditions as conditions} from "./module-exports.ts";
import {findModuleFile,parseJSON,readJSON} from "./module-json.ts";
import {hasHooks,resolveHooks,loadHooks,type ResolveResult,type LoadResult} from "./module-hooks.ts";
export {registerHooks} from "./module-hooks.ts";
export {stripTypeScriptTypes} from "./strip-types.ts";
import {fileURLToPath,pathToFileURL} from "./url-helpers.ts";
import {invalidType} from "./module-errors.ts";
import {inspect} from "node:util";
import {tracingChannel} from "./diagnostics.ts";
import {canonical, getBuiltinModule, isBuiltin} from "./module-builtins.ts";
export {builtinModules, isBuiltin} from "./module-builtins.ts";

const moduleRequireTrace = tracingChannel("module.require");

// No host prefix or home directory is inherited by the application.
let searchRoots:string[] = [];
export const globalPaths:string[] = [];
export function _initPaths() {
  searchRoots = (process.env.NODE_PATH ?? "").split(":").filter(Boolean);
  globalPaths.splice(0, globalPaths.length, ...searchRoots);
}
_initPaths();

function moduleDirectory(filename: string) {
  const file = filename.startsWith("file:") ? fileURLToPath(filename) : filename;
  return posix.dirname(file.endsWith("/") ? file + "index.js" : file);
}

function localPaths(filename: string) {
  let dir = posix.resolve(moduleDirectory(filename));
  const paths: string[] = [];
  for (;;) {
    if (posix.basename(dir) !== "node_modules") paths.push(posix.join(dir, "node_modules"));
    if (dir === posix.dirname(dir)) return paths;
    dir = posix.dirname(dir);
  }
}

function lookupPaths(filename: string, request: string, parent?: Module) {
  if (typeof request !== "string") throw invalidType("request", "string", request);
  if (isBuiltin(request)) return null;
  if (/^\.{1,2}(?:\/|$)/.test(request)) return [moduleDirectory(filename)];
  // User edits to module.paths affect bare requests. Keep NODE_PATH separate
  // so _initPaths() takes effect without mutating any existing module.
  const paths = parent ? parent.paths ?? [] : localPaths(filename);
  return paths.concat(searchRoots);
}

// require.resolve(id, {paths}) searches the supplied roots instead of the
// caller's directory chain. Relative requests resolve against each root and
// bare requests are looked up inside each root's node_modules directory.
function resolvePaths(id:string, options:unknown, file:string, parent?: Module):string[] {
  if(options===undefined || options===null)return lookupPaths(file,id,parent)??[];
  if(typeof options!=="object" || Array.isArray(options))throw invalidType("options","object",options);
  const paths=(options as {paths?:unknown}).paths;
  if(paths===undefined)return lookupPaths(file,id,parent)??[];
  if(!Array.isArray(paths))throw Object.assign(new TypeError("The property 'options.paths' is invalid. Received "+inspect(paths)),{code:"ERR_INVALID_ARG_VALUE"});
  const roots:string[]=[];
  for(const entry of paths){
    if(typeof entry!=="string")throw Object.assign(new TypeError("The \"paths\" argument must be array of strings. Received an instance of Array"),{code:"ERR_INVALID_ARG_TYPE"});
    const resolved=posix.resolve(process.cwd(),entry);
    if(!roots.includes(resolved))roots.push(resolved);
  }
  if(/^\.{1,2}(?:\/|$)/.test(id) || posix.isAbsolute(id))return roots;
  return [...new Set(roots.flatMap(root=>lookupPaths(posix.join(root,"index.js"),id)??[]))];
}

const cache:Record<string,Module> = Object.create(null);
// Two callers in one directory may have different module.paths. Share
// loaded modules by filename, but keep request shortcuts local to the caller.
const aliases = new WeakMap<Module, Map<string, string>>();
const firstParents = new WeakMap<Module, Module | null | undefined>();

function requireStackOf(parent: Module | undefined) {
  const stack: string[] = [];
  const seen = new Set<Module>();
  // module.parent is writable, so even a cycle must produce a finite error.
  while (parent && !seen.has(parent)) {
    seen.add(parent);
    stack.push(parent.filename || parent.id);
    parent = firstParents.get(parent) ?? undefined;
  }
  return stack;
}

// Synthetic filenames support ordinary path lookup only. For the two
// filename-less Node entry points the working directory can supply a
// package scope, but preload has no package-private import privileges.
type PackageParent = {parent: Module; file?: string; imports: boolean};
function packageParent(parent:Module):PackageParent {
  const file=parent.filename;
  if(file)return {parent,file,imports:true};
  const repl=parent.id==="<repl>";
  if(repl || parent.id==="internal/preload"){
    try {return {parent,file:posix.join(process.cwd(),"/"),imports:repl};} catch { /* No package scope. */ }
  }
  return {parent, imports: false};
}

function resolveRequest(id:string,file:string,onlyResolve:boolean,options?:unknown,isMain=false,origin?:PackageParent) {
  if(typeof id!=="string")throw invalidType(onlyResolve?"request":"id","string",id);
  if(!onlyResolve && !id)throw Object.assign(new TypeError("The argument 'id' must be a non-empty string. Received ''"),{code:"ERR_INVALID_ARG_VALUE"});
  const parent = origin?.parent;
  function fallback(request:string,context?:{conditions?:readonly string[]}):ResolveResult {
    if(typeof request!=="string")throw invalidType("path","string",request);
    const active=context?.conditions===undefined?conditions:context.conditions;
    if(!Array.isArray(active)){
      throw Object.assign(new TypeError("The property 'context.conditions' expected an array. Received "+inspect(active)),{code:"ERR_INVALID_ARG_VALUE"});
    }
    let url:string,format:string|undefined;
    if(isBuiltin(request)){
      url=request.startsWith("node:")?request:"node:"+request;
      if(!onlyResolve && request.startsWith("node:"))format="builtin";
    } else {
      const base=request.startsWith("#") && !origin?.imports?undefined:origin?.file;
      // A resolve hook may change a bare request into a relative path (or
      // vice versa). Choose roots for the request that reaches the fallback.
      const roots = resolvePaths(request, options, file, parent);
      const target = request && findModuleFile(request, roots, active, base);
      if(!target){
        if(!onlyResolve && request.startsWith("node:"))throw Object.assign(new Error("No such built-in module: "+request),{code:"ERR_UNKNOWN_BUILTIN_MODULE"});
        let message="Cannot find module '"+request+"'";
        const requireStack = requireStackOf(parent);
        if (requireStack.length) message += "\nRequire stack:\n- " + requireStack.join("\n- ");
        throw Object.assign(new Error(message), {code: "MODULE_NOT_FOUND", requireStack});
      }
      format=mainEntry(target)?.format;
      url=pathToFileURL(target).href;
    }
    return Object.setPrototypeOf({url,format,importAttributes:undefined},null);
  }
  if(!hasHooks())return fallback(id);
  const parentURL = !isMain && parent?.filename ? pathToFileURL(file).href : undefined;
  return resolveHooks(id, {parentURL, importAttributes: undefined, conditions}, fallback);
}

function resolvedName(request:string,url:string){
  if(url.startsWith("file:"))return fileURLToPath(url);
  if(url.startsWith("node:") && url!==request && canonical(url)===url.slice(5))return url.slice(5);
  return url;
}

function loadRequest(resolution:ResolveResult, mod?:Module){
  const {url,importAttributes}=resolution;
  const compiled=mod?.filename && url.startsWith("file:") ? mainEntry(mod.filename) : undefined;
  let selected=false;
  const format=resolution.format ?? compiled?.format ?? (url.startsWith("node:")?"builtin":url.endsWith(".json")?"json":url.endsWith(".node")?"addon":undefined);
  function fallback(target:string,context:{format?:string|undefined}):LoadResult {
    if(target.startsWith("node:"))return {source:null,format:"builtin"};
    if(compiled && target===url && context.format===compiled.format){
      selected=true;
      return {format:compiled.format,source:null};
    }
    if(context.format==="addon" && target.startsWith("file:") && target.endsWith(".node"))
      return {source:null,format:"addon"};
    if(context.format==="json" || target.endsWith(".json"))return readJSON(target);
    throw Object.assign(new Error("Unsupported module format for "+target),{code:"ERR_UNKNOWN_MODULE_FORMAT"});
  }
  const {format:loadedFormat,source}=hasHooks()
    ? loadHooks(url,{format,importAttributes,conditions},fallback)
    : fallback(url,{format});
  const effectiveFormat=loadedFormat??format;
  if(effectiveFormat==="builtin"){
    const builtin = getBuiltinModule(url);
    if (builtin === undefined) {
      throw Object.assign(new Error("No such built-in module: "+url),{code:"ERR_UNKNOWN_BUILTIN_MODULE"});
    }
    return builtin;
  }
  if(effectiveFormat==="addon" && mod?.filename && url.startsWith("file:") && source==null){
    process.dlopen(mod,mod.filename);
    return mod.exports;
  }
  if(selected && compiled && mod?.filename && source==null && effectiveFormat===compiled.format){
    // Only the build-time factory may execute. A hook supplying source text
    // cannot turn a runtime string into an executable JavaScript module.
    const local=makeRequire(mod,mod.filename);
    compiled.factory.call(mod.exports,mod.exports,local,mod,mod.filename,posix.dirname(mod.filename));
    return mod.exports;
  }
  if(effectiveFormat==="json")return parseJSON(resolvedName("",url),source);
  throw Object.assign(new Error("Unsupported module format for "+url),{code:"ERR_UNKNOWN_MODULE_FORMAT"});
}

function requireFrom(parent:Module,file:string,id:string):unknown {
  if(!moduleRequireTrace.hasSubscribers)return requireFromImpl(parent,file,id);
  const context = Object.assign(Object.create(null), {parentFilename:parent.filename,id});
  return moduleRequireTrace.traceSync(() => requireFromImpl(parent,file,id), context);
}

function requireFromImpl(parent:Module,file:string,id:string):unknown {
  // Hooks may turn any request into a package import. Key the shortcut by
  // the same parent used by fallback(), even for an apparently bare name.
  const origin=packageParent(parent);
  const alias=typeof id==="string"?JSON.stringify([posix.dirname(file),id,origin.file,origin.imports]):"";
  let shortcuts = aliases.get(parent);
  const previous = shortcuts?.get(alias);
  if(previous!==undefined){
    const existing=cache[previous];
    if(existing){
      if(!parent.children.includes(existing))parent.children.push(existing);
      return existing.exports;
    }
    shortcuts?.delete(alias);
  }
  const resolution=resolveRequest(id,file,false,undefined,false,origin);
  // Node permits an explicit local cache entry to shadow a bare builtin.
  // A node: request, a redirected hook or an unregistered name never gets
  // that shortcut. The host's builtin registry is independent of this cache.
  const builtin=resolution.url.startsWith("node:");
  if(builtin && (id.startsWith("node:") || resolution.url!=="node:"+id || !isBuiltin(id) || !Object.hasOwn(cache,id))){
    return loadRequest(resolution);
  }
  const filename=builtin?id:resolvedName(id,resolution.url);
  const existing=cache[filename];
  if(existing){
    if(!parent.children.includes(existing))parent.children.push(existing);
    return existing.exports;
  }
  if(builtin)return loadRequest(resolution);
  const mod=new Module(filename,parent);
  cache[filename]=mod;
  if (!shortcuts) {
    shortcuts = new Map();
    aliases.set(parent, shortcuts);
  }
  shortcuts.set(alias,filename);
  try {
    initialize(mod,filename,resolution);
    return mod.exports;
  } catch(error) {
    delete cache[filename];
    shortcuts.delete(alias);
    const index=parent.children.indexOf(mod);
    if(index>=0)parent.children.splice(index,1);
    throw error;
  }
}

function initialize(mod:Module,filename:string,resolution:ResolveResult) {
  if(mod.loaded)throw Object.assign(new Error("Module already loaded"),{code:"ERR_INTERNAL_ASSERTION"});
  mod.filename=filename;
  mod.paths ??= localPaths(posix.resolve(filename));
  mod.exports=loadRequest(resolution,mod);
  mod.loaded=true;
}

function createMainModule(filename: string) {
  const main = new Module(filename, null);
  Object.defineProperty(main, "id", {value: ".", enumerable: true, configurable: true, writable: true});
  main.filename = filename;
  main.paths = localPaths(filename);
  Object.assign(process, {mainModule: main});
  return main;
}

// Bootstrap consumes this factory privately. The global require, require.main
// and process.mainModule must all use the same caller and local search paths.
export function createMainRequire(filename: string) {
  return makeRequire(createMainModule(filename), filename);
}

const startedESM = new Set<string>();
export function runMain(main:unknown=process.argv[1]):void {
  if(typeof main!=="string")throw invalidType("paths[0]","string",main);
  const resolution=resolveRequest(main,posix.resolve("index.js"),false,undefined,true);
  if(resolution.url.startsWith("node:")){
    loadRequest(resolution);
    return undefined;
  }
  const target=resolvedName("",resolution.url);
  if(mainEntry(target)?.format==="module"){
    if(startedESM.has(target))return;
    startedESM.add(target);
    // A prebundled ESM entry executes after the caller's current promise jobs.
    queueMicrotask(()=>queueMicrotask(()=>initialize(new Module(target),target,resolution)));
    return;
  }
  if(cache[target])return;
  const mod = createMainModule(target);
  cache[target]=mod;
  try {
    initialize(mod,target,resolution);
  } catch(error) {
    delete cache[target];
    throw error;
  }
  return undefined;
}

Object.defineProperty(runMain,"name",{value:"executeUserEntryPoint",configurable:true});

export function createRequire(filename: string | URL) {
  let file=typeof filename==="string"?filename:filename instanceof URL?filename.href:"";
  if(!posix.isAbsolute(file)){
    try {file=fileURLToPath(file)}
    catch {
      const message="The argument 'filename' must be a file URL object, file URL string, or absolute path string. Received "+inspect(filename);
      throw Object.assign(new TypeError(message),{code:"ERR_INVALID_ARG_VALUE"});
    }
  }
  if(file.endsWith("/"))file+="noop.js";
  const parent=new Module(file);
  parent.filename=file;
  parent.paths=localPaths(file);
  return makeRequire(parent,file);
}

function makeRequire(parent:Module,file:string) {
  const load=(id:string)=>requireFrom(parent,file,id);
  const resolve=(id:string,options?:unknown)=>{
    if(typeof id!=="string")throw invalidType("request","string",id);
    return resolvedName(id,resolveRequest(id,file,true,options,false,packageParent(parent)).url);
  };
  return Object.assign(load,{main:process.mainModule,cache,resolve:Object.assign(resolve,{paths:(id:string)=>lookupPaths(file,id,parent)})});
}

import {posix} from "node:path";
export {SourceMap} from "./source-map.ts";
import {call as callCompileCacheHost} from "./compile-cache-host.ts";
export const constants = Object.freeze(Object.assign(Object.create(null), {
  compileCacheStatus:Object.freeze(Object.assign(Object.create(null), {FAILED:0, ENABLED:1, ALREADY_ENABLED:2, DISABLED:3})),
}));

// Compile cache state is realm-local. The native bridge owns the on-disk
// cache; this module validates options and forwards the virtual directory.
const COMPILE_CACHE_STATUS = constants.compileCacheStatus;
let compileCacheDir: string | undefined;

type CompileCacheResult = {
  status: number;
  message?: string;
  directory?: string;
};

function compileCacheDisabled(): boolean {
  return process.env.NODE_DISABLE_COMPILE_CACHE === "1";
}

function compileCacheDirectoryValue(value: unknown): string {
  if (typeof value !== "string") {
    throw Object.assign(new TypeError("cacheDir should be a string"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  return value;
}

let compileCacheTmpdir: string | undefined;

function defaultCompileCacheDirectory(): string {
  if (compileCacheTmpdir === undefined) {
    const os = process.getBuiltinModule("os") as {tmpdir?: () => string} | undefined;
    compileCacheTmpdir = os?.tmpdir?.() ?? "/tmp";
  }
  return posix.join(compileCacheTmpdir, "node-compile-cache");
}

function compileCacheOptions(options: unknown): {directory: string; portable: unknown} {
  let directory: unknown;
  let portable: unknown;
  if (typeof options === "string") {
    directory = options;
  } else if (options !== undefined) {
    if (typeof options !== "object" || options === null) {
      throw Object.assign(new TypeError("cacheDir should be a string"), {code: "ERR_INVALID_ARG_TYPE"});
    }
    const record = options as {directory?: unknown; portable?: unknown};
    directory = record.directory;
    portable = record.portable;
  }
  if (directory === undefined) {
    directory = process.env.NODE_COMPILE_CACHE || defaultCompileCacheDirectory();
  }
  if (portable === undefined) portable = process.env.NODE_COMPILE_CACHE_PORTABLE === "1";
  return {directory: compileCacheDirectoryValue(directory), portable};
}

export function enableCompileCache(options?: unknown): CompileCacheResult {
  const {directory: requested} = compileCacheOptions(options);
  if (compileCacheDir !== undefined) {
    return {status: COMPILE_CACHE_STATUS.ALREADY_ENABLED, directory: compileCacheDir};
  }
  if (compileCacheDisabled()) {
    return {status: COMPILE_CACHE_STATUS.DISABLED, message: "Disabled by NODE_DISABLE_COMPILE_CACHE"};
  }
  const resolvedBase = posix.resolve(process.cwd(), requested);
  const versioned = posix.join(resolvedBase, "v24.24.0-" + process.arch + "-spidermonkey");
  try {
    const fs = process.getBuiltinModule("fs");
    if (!fs) throw Object.assign(new Error("Filesystem is not available"), {code: "ERR_COMPILE_CACHE_UNAVAILABLE"});
    const existing = fs.statSync(resolvedBase, {throwIfNoEntry: false});
    if (existing !== undefined && !existing.isDirectory()) {
      throw Object.assign(new Error("Cannot create cache directory: not a directory"), {code: "ENOTDIR"});
    }
    fs.mkdirSync(versioned, {recursive: true});
    callCompileCacheHost("compile_cache_enable", versioned);
  } catch (error) {
    const code = (error as {code?: unknown}).code;
    const message = code === "ENOTDIR"
      ? "Cannot create cache directory: not a directory"
      : error instanceof Error ? error.message : String(error);
    return {status: COMPILE_CACHE_STATUS.FAILED, message};
  }
  compileCacheDir = versioned;
  return {status: COMPILE_CACHE_STATUS.ENABLED, directory: resolvedBase};
}

export function flushCompileCache(): void {
  if (compileCacheDir === undefined) return;
  callCompileCacheHost("compile_cache_flush");
}

export function getCompileCacheDir(): string | undefined {
  return compileCacheDir;
}

// Build tools use the CommonJS wrapper as data. No runtime evaluation is involved.
export const wrapper = ["(function (exports, require, module, __filename, __dirname) { ","\n});"];
export function wrap(source: string) {return wrapper[0]+source+wrapper[1];}
export class Module {
  readonly id: string;
  readonly path: string;
  exports: unknown = {};
  filename: string | null = null;
  loaded = false;
  declare paths?:string[];
  readonly children: Module[] = [];
  constructor(id = "", parent?: Module | null) {
    this.id = id;
    this.path = posix.dirname(id);
    firstParents.set(this, parent);
    parent?.children.push(this);
  }
  get parent() { return firstParents.get(this); }
  set parent(parent: Module | null | undefined) { firstParents.set(this, parent); }
  require(id:string) {return requireFrom(this,this.filename??"/index.js",id);}
  load(filename:string) {
    if(typeof filename!=="string")throw invalidType("path","string",filename);
    initialize(this,filename,{url:pathToFileURL(filename).href});
  }
}
// Node installs these functions by assignment on the prototype.
Object.defineProperty(Module.prototype,"load",{enumerable:true});
Object.defineProperty(Module.prototype.load,"name",{value:"",configurable:true});
Object.defineProperty(Module.prototype,"require",{enumerable:true});
// The builtin preload phase ends when the realm publishes its registry.
Object.defineProperty(Module.prototype, "isPreloading", {
  get: () => !Object.hasOwn(globalThis, "__cavettoNodeModules"),
});
export {findPackageJSON} from "./package-json.ts";
export {getSourceMapsSupport, setSourceMapsSupport, findSourceMap} from "./source-map-cache.ts";

// Live named ESM bindings are refreshed by the generated wrappers. The
// synchronizer is realm-local and is not exposed on the public module object.
const esmSync = new Set<() => void>();
export function syncBuiltinESMExports(): void {
  for (const refresh of [...esmSync]) refresh();
}
Object.defineProperty(globalThis, "__cavettoRegisterBuiltinESM", {
  value: (refresh: unknown): void => {
    if (typeof refresh !== "function") throw invalidType("refresh", "function", refresh);
    esmSync.add(refresh as () => void);
  },
  writable: false, configurable: false, enumerable: false,
});
