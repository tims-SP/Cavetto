// Spec: docs/specs/node-compat.md
// Files come exclusively from the application filesystem, never the build host.
import {Buffer} from "node:buffer";
import {posix} from "node:path";
import {fileURLToPath} from "./url-helpers.ts";
import type {LoadResult} from "./module-hooks.ts";

export function findJSON(id:string, parent:string, roots:string[]) {
  const fs=process.getBuiltinModule("fs");
  if(!fs || id.startsWith("node:"))return;
  const relative=/^\.{1,2}(?:\/|$)/.test(id);
  const bases=posix.isAbsolute(id)?["/"]:relative?[posix.dirname(parent)]:roots;
  for(const base of bases){
    const path=posix.resolve(base,id);
    const candidates=path.endsWith(".json")?[path]:[path+".json",posix.join(path,"index.json")];
    for(const name of candidates){
      if(fs.statSync(name,{throwIfNoEntry:false})?.isFile())return fs.realpathSync(name);
    }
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
    if(error instanceof SyntaxError)error.message=name+": "+error.message;
    throw error;
  }
}
