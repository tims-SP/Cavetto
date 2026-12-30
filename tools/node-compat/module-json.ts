// Spec: docs/specs/node-compat.md
// Resolve only application files and functions already compiled into this bundle.
import {mainEntry} from "./module-main.ts";
import {packageImports, packageSelf} from "./package-json.ts";
import {commonJSConditions, invalidTarget, packageTarget} from "./module-exports.ts";
import {Buffer} from "node:buffer";
import {posix} from "node:path";
import {fileURLToPath} from "./url-helpers.ts";
import type {LoadResult} from "./module-hooks.ts";

type FS = typeof import("node:fs");
function isFile(fs:FS, name:string) {
  return fs.statSync(name,{throwIfNoEntry:false})?.isFile() === true;
}
function isDirectory(fs:FS, name:string) {
  return fs.statSync(name,{throwIfNoEntry:false})?.isDirectory() === true;
}
function invalidPackage(manifest:string):never {
  throw Object.assign(new Error("Invalid package config "+manifest+"."),{code:"ERR_INVALID_PACKAGE_CONFIG"});
}
function readManifest(fs:FS, manifest:string):Record<string,unknown> {
  let text:string;
  try {text=fs.readFileSync(manifest,"utf8");}
  catch(error){
    if((error as {code?:unknown}).code==="ENOENT")invalidPackage(manifest);
    throw error;
  }
  let data:unknown;
  try {data=JSON.parse(text.replace(/^\uFEFF/,""));}
  catch {invalidPackage(manifest);}
  if(!data || typeof data!=="object" || Array.isArray(data))invalidPackage(manifest);
  return data as Record<string,unknown>;
}
// Only resolve files visible in the application. Do not open a native
// library here. The extension handler is subject to the process policy.
function moduleFile(fs:FS, target:string):string|undefined {
  const files=target.endsWith(".json")||target.endsWith(".node")?[target]:[target+".json",target+".node"];
  for(const file of files)if(isFile(fs,file))return fs.realpathSync(file);
}
function packageEntry(fs: FS, dir: string, request: string): string | undefined {
  const manifest = posix.join(dir, "package.json");
  const main = isFile(fs, manifest) ? readManifest(fs, manifest).main : undefined;
  const index = posix.join(dir, "index");
  if (typeof main !== "string" || !main) return moduleFile(fs, index);

  const target = posix.resolve(dir, main);
  if (target !== dir && target.startsWith(dir === "/" ? "/" : dir + "/")) {
    if (mainEntry(target)) return target;
    const found = moduleFile(fs, target);
    if (found) return found;
    if (isDirectory(fs, target)) {
      const nested = moduleFile(fs, posix.join(target, "index"));
      if (nested) return nested;
    }
  }

  // An explicit main owns this lookup. A broken package must not silently
  // resolve to another installation farther up the caller's search path.
  const fallback = moduleFile(fs, index);
  if (!fallback) {
    const message = `Cannot find module '${target}'. Please verify that the package.json has a valid "main" entry`;
    throw Object.assign(new Error(message),
      {code: "MODULE_NOT_FOUND", path: manifest, requestPath: request});
  }
  if (target !== dir) {
    process.emitWarning("Invalid 'main' field in '" + manifest + "' of '" + main +
      "'. Please either fix that or report it to the module author", "DeprecationWarning", "DEP0128");
  }
  return fallback;
}
function resolvePath(fs: FS, path: string, request: string, directoryOnly: boolean): string | undefined {
  if (!directoryOnly) {
    if (mainEntry(path)) return path;
    const found = moduleFile(fs, path);
    if (found) return found;
  }
  if (isDirectory(fs, path)) return packageEntry(fs, path, request);
}
// Both package maps terminate at an exact private JSON file. No extension
// probing, main entry, native addon or second package search is permitted.
function mappedFile(
  fs: FS, manifest: string, map: unknown, subpath: string, conditions: readonly string[], importer?: string,
) {
  const dir = posix.dirname(manifest);
  const target = packageTarget(map, subpath, manifest, conditions, importer);
  const path = posix.join(dir, target);
  if (!path.endsWith(".json") || !isFile(fs, path)) {
    throw Object.assign(new Error("Cannot find module '" + path + "'"), {code: "MODULE_NOT_FOUND", path: dir});
  }
  const file = fs.realpathSync(path);
  const relative = posix.relative(fs.realpathSync(dir), file);
  if (!relative || !relative.endsWith(".json") || posix.isAbsolute(relative) ||
      relative.split("/").some(part => part === ".." || part.toLowerCase() === "node_modules")) {
    invalidTarget(manifest, subpath, target, importer);
  }
  return file;
}

export function findModuleFile(
  id: string, roots: string[], conditions: readonly string[] = commonJSConditions, parentFile?: string,
) {
  const fs=process.getBuiltinModule("fs");
  if(!fs || id.startsWith("node:"))return;
  if (id.startsWith("#")) {
    if (!parentFile) return;
    const scope = packageImports(fs, parentFile, id);
    return scope && mappedFile(fs, scope.manifest, scope.map, id, conditions, parentFile);
  }
  const parts = id.split("/");
  const name = parts.splice(0, id.startsWith("@") ? 2 : 1);
  const bare = name.every(part => part && part !== "." && part !== "..");
  const subpath = parts.length ? "./" + parts.join("/") : ".";
  if (bare && parentFile) {
    const self = packageSelf(fs, parentFile, name.join("/"));
    if (self) return mappedFile(fs, self.manifest, self.map, subpath, conditions);
  }
  // resolve() erases a trailing slash, "." or "..". Such requests must
  // select the directory even when a sibling JSON file shares its name.
  const directoryOnly = /(?:^|\/)\.{0,2}$/.test(id);
  const bases=posix.isAbsolute(id)?["/"]:roots;
  for(const base of bases){
    if (bare) {
      const dir = posix.resolve(base, ...name);
      const manifest = posix.join(dir, "package.json");
      if (isFile(fs, manifest)) {
        const data = readManifest(fs, manifest);
        if (Object.hasOwn(data, "exports") && data.exports != null) {
          return mappedFile(fs, manifest, data.exports, subpath, conditions);
        }
      }
    }
    const path=posix.resolve(base,id);
    const found = resolvePath(fs, path, id, directoryOnly);
    if(found)return found;
  }
}

export function readJSON(url:string):LoadResult {
  const fs=process.getBuiltinModule("fs");
  if(!fs || !url.startsWith("file:")){
    throw Object.assign(new Error("Cannot load module "+url),{code:"MODULE_NOT_FOUND"});
  }
  return {source:fs.readFileSync(fileURLToPath(url),"utf8"),format:"json"};
}

export function parseJSON(name:string,source:LoadResult["source"]):unknown {
  if(source==null)throw Object.assign(new Error("Missing JSON source for "+name),{code:"ERR_INVALID_RETURN_PROPERTY_VALUE"});
  const text=typeof source==="string" ? source :
    ArrayBuffer.isView(source) ? Buffer.from(source.buffer,source.byteOffset,source.byteLength).toString("utf8") :
    Buffer.from(source).toString("utf8");
  try{return JSON.parse(text.replace(/^\uFEFF/,""))}
  catch(error){
    if(error instanceof SyntaxError){
      const message=error.message.startsWith("JSON.parse: unexpected end of data at ")
        ? "Unexpected end of JSON input" : error.message;
      error.message=name+": "+message;
    }
    throw error;
  }
}
