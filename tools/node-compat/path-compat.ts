// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

const WIN32_SEP="\\";
function invalid(name:string,type:string,value:unknown):never {
  throw Object.assign(new TypeError('The "'+name+'" argument must be of type '+type+'. Received '+received(value)),{code:"ERR_INVALID_ARG_TYPE"});
}
function winDeviceName(name: string): boolean {
  const upper = name.toUpperCase();
  if (upper === "CON" || upper === "PRN" || upper === "AUX" || upper === "NUL") {
    return true;
  }
  const match = /^(?:COM|LPT)([1-9])$/.exec(upper);
  if (match !== null) {
    return true;
  }
  if (/^(?:COM|LPT)[¹²³]$/.test(upper)) {
    return true;
  }
  return false;
}


function device(part:string) {
  const colon=part.indexOf(":");
  return colon>0 && winDeviceName(part.slice(0,colon));
}

// Preserve the package's virtual cwd. Normalize drive-like text in a
// relative path without allowing it to become an absolute path.
export function installPathCompat(path:typeof import("node:path")) {
  const cwd=()=>globalThis.process.cwd();
  for(const api of [path.posix,path.win32]){
    const {parse,format,join,normalize,isAbsolute,relative,basename,dirname,extname,resolve}=api;
    api.parse=value=>{
      if(typeof value!=="string")invalid("path","string",value);
      return parse(value);
    };
    api.format=value=>{
      if(value===null||typeof value!=="object")invalid("pathObject","object",value);
      return format(value);
    };
    api.join=(...parts)=>{
      for(const part of parts)if(typeof part!=="string")invalid("path","string",part);
      return join(...parts);
    };
    api.normalize=input=>{
      if(typeof input!=="string")invalid("path","string",input);
      return normalize(input);
    };
    api.isAbsolute=input=>{
      if(typeof input!=="string")invalid("path","string",input);
      return isAbsolute(input);
    };
    api.relative=(from,to)=>{
      if(typeof from!=="string")invalid("from","string",from);
      if(typeof to!=="string")invalid("to","string",to);
      return relative(from,to);
    };
    api.basename=(input,suffix)=>{
      if(typeof input!=="string")invalid("path","string",input);
      if(suffix!==undefined&&typeof suffix!=="string")invalid("suffix","string",suffix);
      return basename(input,suffix);
    };
    api.dirname=input=>{
      if(typeof input!=="string")invalid("path","string",input);
      return dirname(input);
    };
    api.extname=input=>{
      if(typeof input!=="string")invalid("path","string",input);
      return extname(input);
    };
    api.resolve=(...paths)=>{
      // A drive-relative segment binds the drive before an earlier root is
      // found. Roots on other drives cannot replace the virtual directory.
      let drive: string | undefined;
      let rooted = false;
      for (let i = paths.length - 1; i >= 0; i--) {
        const value = paths[i];
        if (typeof value !== "string") invalid("paths[" + i + "]", "string", value);
        if (api === path.posix) {
          if (isAbsolute(value)) return resolve(...paths);
          continue;
        }
        const current = /^[a-z]:/i.exec(value)?.[0].toLowerCase();
        if (current) {
          if (drive && drive !== current) continue;
          drive = current;
        } else if (/^[\\/]{2}[^\\/]+[\\/]+[^\\/]+/.test(value)) {
          if (drive) continue;
          return resolve(...paths);
        }
        rooted ||= isAbsolute(value);
        if (rooted && drive) return resolve(...paths);
      }
      // Both lexical path dialects run inside the same app. The package
      // assumes a fixed root, so read the current virtual directory here.
      return resolve(cwd(), ...paths);
    };
  }
  const {win32}=path;
  const {normalize,join}=win32;
  win32.normalize=input=>{
    if(typeof input!=="string")invalid("path","string",input);
    if(!input.includes(":")||/^(?:[a-z]:|[\\/])/i.test(input))return normalize(input);
    if(device(input)){
      const end=input.indexOf(":")+1;
      const tail=input.slice(end).replace(/^[\\/]+/,"");
      const relative=normalize(".\\"+tail);
      return ".\\"+input.slice(0,end)+relative;
    }
    const result=normalize(input);
    return /^[a-z]:/i.test(result)||/:(?:[\\/]|$)/.test(input)?".\\"+result:result;
  };
  win32.join=(...parts)=>{
    if(!parts.every(p=>typeof p==="string"))return join(...parts);
    const strings=parts.filter(Boolean);
    const first=strings[0]??"";
    let joined=strings.join(WIN32_SEP);
    if(joined.includes(":") && joined.split(WIN32_SEP).some(device)){
      if(!/^[\\/]{2}[^\\/]/.test(first))joined=joined.replace(/^[\\/]{2,}/,"\\");
      return joined.replaceAll("/",WIN32_SEP);
    }
    return join(...parts);
  };
}
