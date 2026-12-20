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
// A package directory resolves through its manifest main, then index.json.
// Nested main paths are walked one segment at a time so a directory main can
// itself fall back to its own index.json without recursing.
function packageEntry(fs:FS, dir:string):string|undefined {
  const manifest=posix.join(dir,"package.json");
  if(isFile(fs,manifest)){
    const data=readManifest(fs,manifest);
    const main=data.main;
    if(typeof main==="string" && main.length>0){
      const target=posix.resolve(dir,main);
      if(target!==dir && (target+"/").startsWith(dir+"/")){
        if(mainEntry(target))return target;
        const direct=target.endsWith(".json")?target:target+".json";
        if(isFile(fs,direct))return fs.realpathSync(direct);
        if(isDirectory(fs,target)){
          const nested=posix.join(target,"index.json");
          if(isFile(fs,nested))return fs.realpathSync(nested);
        }
      }
    }
  }
  const index=posix.join(dir,"index.json");
  if(isFile(fs,index))return fs.realpathSync(index);
}
function resolvePath(fs:FS, path:string):string|undefined {
  if(path.endsWith(".json"))return isFile(fs,path)?fs.realpathSync(path):undefined;
  const file=path+".json";
  if(isFile(fs,file))return fs.realpathSync(file);
  if(isDirectory(fs,path))return packageEntry(fs,path);
}
export function findModuleFile(id:string, roots:string[]) {
  const fs=process.getBuiltinModule("fs");
  if(!fs || id.startsWith("node:"))return;
  const bases=posix.isAbsolute(id)?["/"]:roots;
  for(const base of bases){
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
