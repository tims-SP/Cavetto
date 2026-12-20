// Spec: docs/specs/node-compat.md
// Static application modules are bundled by esbuild. Dynamic access is restricted
// to the host registry and never reads or compiles source at runtime.
import {fileURLToPath} from "./url-helpers.ts";
import {invalidType} from "./module-errors.ts";
declare const __CAVETTO_BUILTINS__: string[];

const names = new Set(__CAVETTO_BUILTINS__);
export const builtinModules = Object.freeze([...names]);
function canonical(id: string): string | undefined {
  if (names.has(id)) return id;
  if (id.startsWith("node:")) {
    const name = id.slice(5);
    if (!name.startsWith("node:") && names.has(name)) return name;
  }
  return undefined;
}

export function isBuiltin(id: unknown): boolean {
  return typeof id === "string" && canonical(id) !== undefined;
}

function resolve(id: string): string {
  if (typeof id !== "string") {
    throw Object.assign(new TypeError("Module id must be a string"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (!isBuiltin(id)) {
    throw Object.assign(new Error(`Cannot find module '${id}'`), {
      code: id.startsWith("node:") ? "ERR_UNKNOWN_BUILTIN_MODULE" : "MODULE_NOT_FOUND",
    });
  }
  return id;
}

// No host prefix or home directory is inherited by the application.
let searchRoots:string[] = [];
export const globalPaths:string[] = [];
export function _initPaths() {
  searchRoots = (process.env.NODE_PATH ?? "").split(":").filter(Boolean);
  globalPaths.splice(0, globalPaths.length, ...searchRoots);
}
_initPaths();

function lookupPaths(filename:string, request:string) {
  if (typeof request !== "string") throw invalidType("request", "string", request);
  if (isBuiltin(request)) return null;
  const file = filename.startsWith("file:") ? fileURLToPath(filename) : filename;
  let dir = posix.dirname(file.endsWith("/") ? file+"index.js" : file);
  if (/^\.{1,2}(?:\/|$)/.test(request)) return [dir];
  const paths:string[] = [];
  for (;;) {
    if (posix.basename(dir) !== "node_modules") paths.push(posix.join(dir, "node_modules"));
    if (dir === posix.dirname(dir)) break;
    dir = posix.dirname(dir);
  }
  return paths.concat(searchRoots);
}

export function createRequire(filename: string | URL) {
  const file = typeof filename === "string" ? filename : filename instanceof URL ? filename.href : "";
  if (!/^(?:\/|[a-z]:[\\/]|file:\/\/\/)/i.test(file)) {
    throw Object.assign(new TypeError("Expected an absolute path or file URL"), {
      code: "ERR_INVALID_ARG_VALUE",
    });
  }
  const load = (id: string) => {
    const key = canonical(resolve(id));
    const host = globalThis as typeof globalThis & {__cavettoNodeModules: Record<string, unknown>};
    if (!key || !Object.hasOwn(host.__cavettoNodeModules, key)) {
      throw Object.assign(new Error(`Unavailable builtin '${id}'`), {code: "MODULE_NOT_FOUND"});
    }
    return host.__cavettoNodeModules[key];
  };
  return Object.assign(load, {main:process.mainModule,resolve: Object.assign((id:string) => resolve(id), {paths: (id: string) => lookupPaths(file,id)})});
}

import {posix} from "node:path";
export {SourceMap} from "./source-map.ts";
export const constants = Object.assign(Object.create(null), {
  compileCacheStatus:Object.assign(Object.create(null), {FAILED:0, ENABLED:1, ALREADY_ENABLED:2, DISABLED:3}),
});
// Build tools use the CommonJS wrapper as data. No runtime evaluation is involved.
export const wrapper = ["(function (exports, require, module, __filename, __dirname) { ","\n});"];
export function wrap(source: string) {return wrapper[0]+source+wrapper[1];}
export class Module {
  readonly id: string;
  readonly path: string;
  exports: unknown = {};
  filename: string | null = null;
  loaded = false;
  readonly children: Module[] = [];
  #parent: Module | undefined;
  constructor(id = "", parent?: Module) {
    this.id = id;
    this.path = posix.dirname(id);
    this.#parent = parent;
    parent?.children.push(this);
  }
  get parent() {return this.#parent;}
  require(id: string) {return createRequire(this.filename ?? "/index.js")(id);}
}
// The builtin preload phase ends when the realm publishes its registry.
Object.defineProperty(Module.prototype, "isPreloading", {
  get: () => !Object.hasOwn(globalThis, "__cavettoNodeModules"),
});
export {findPackageJSON} from "./package-json.ts";
export {getSourceMapsSupport, setSourceMapsSupport, findSourceMap} from "./source-map-cache.ts";
