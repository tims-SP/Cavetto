// Spec: docs/specs/node-compat.md
// Resolve only application files and functions already compiled into this bundle.
import {mainEntry} from "./module-main.ts";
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
function packageEntry(fs:FS, dir:string):string|undefined {
  const manifest=posix.join(dir,"package.json");
  if(isFile(fs,manifest)){
    const data=readManifest(fs,manifest);
    const main=data.main;
    if(typeof main==="string" && main.length>0){
      const target=posix.resolve(dir,main);
      if(target!==dir && (target+"/").startsWith(dir+"/")){
        if(mainEntry(target))return target;
        const found=moduleFile(fs,target);
        if(found)return found;
        if(isDirectory(fs,target)){
          const nested=moduleFile(fs,posix.join(target,"index"));
          if(nested)return nested;
        }
      }
    }
  }
  return moduleFile(fs,posix.join(dir,"index"));
}
function resolvePath(fs:FS, path:string):string|undefined {
  const found=moduleFile(fs,path);
  if(found)return found;
  if(isDirectory(fs,path))return packageEntry(fs,path);
}
// Match the CommonJS conditions from module.ts in declaration order.
// A null target explicitly blocks later matching conditions.
function selectTarget(value: unknown, manifest: string): string | null | undefined {
  if (typeof value === "string" || value === null || value === undefined) return value;
  if (typeof value !== "object" || Array.isArray(value)) {
    throw Object.assign(new Error("Invalid exports target in " + manifest), {code: "ERR_INVALID_PACKAGE_TARGET"});
  }
  const entries = Object.entries(value);
  if (entries.some(([key]) => /^(0|[1-9]\d*)$/.test(key))) invalidPackage(manifest);
  for (const [key, target] of entries) {
    if (["node", "require", "node-addons", "module-sync", "default"].includes(key)) {
      const match = selectTarget(target, manifest);
      if (match !== undefined) return match;
    }
  }
}

// Only bare package requests go through exports. Once a map is found,
// never fall through to main, extension probing or a parent package.
function packageExport(fs: FS, dir: string, subpath: string): string | undefined {
  const manifest = posix.join(dir, "package.json");
  if (!isFile(fs, manifest)) return;
  const data = readManifest(fs, manifest);
  if (!Object.hasOwn(data, "exports") || data.exports == null) return;
  const map = data.exports;
  let selected: unknown = subpath === "." ? map : undefined;
  if (typeof map === "object" && !Array.isArray(map)) {
    const keys = Object.keys(map);
    if (keys.some(key => key.startsWith("."))) {
      if (keys.some(key => !key.startsWith("."))) invalidPackage(manifest);
      selected = Object.getOwnPropertyDescriptor(map, subpath)?.value;
    }
  }
  const target = selectTarget(selected, manifest);
  if (target == null) {
    throw Object.assign(new Error("Package subpath '" + subpath + "' is not defined by \"exports\" in " + manifest),
      {code: "ERR_PACKAGE_PATH_NOT_EXPORTED"});
  }
  function invalidTarget(): never {
    throw Object.assign(new Error("Invalid exports target in " + manifest), {code: "ERR_INVALID_PACKAGE_TARGET"});
  }
  // Resolve an exact JSON file, never a URL, a native addon or source code.
  if (!target.startsWith("./") || /[\\%?#*\0]/.test(target) ||
      target.slice(2).split("/").some(part => !part || part === "." || part === ".." ||
        part.toLowerCase() === "node_modules")) invalidTarget();
  const path = posix.join(dir, target);
  if (!path.endsWith(".json") || !isFile(fs, path)) {
    throw Object.assign(new Error("Cannot find module '" + path + "'"), {code: "MODULE_NOT_FOUND"});
  }
  const file = fs.realpathSync(path);
  if (!file.startsWith(fs.realpathSync(dir) + "/") || !file.endsWith(".json")) invalidTarget();
  return file;
}

export function findModuleFile(id:string, roots:string[]) {
  const fs=process.getBuiltinModule("fs");
  if(!fs || id.startsWith("node:"))return;
  const parts = id.split("/");
  const name = parts.splice(0, id.startsWith("@") ? 2 : 1);
  const bare = name.every(part => part && part !== "." && part !== "..");
  const bases=posix.isAbsolute(id)?["/"]:roots;
  for(const base of bases){
    if (bare) {
      const dir = posix.resolve(base, ...name);
      const found = packageExport(fs, dir, parts.length ? "./" + parts.join("/") : ".");
      if (found) return found;
    }
    const path=posix.resolve(base,id);
    if(mainEntry(path))return path;
    const found=resolvePath(fs,path);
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
