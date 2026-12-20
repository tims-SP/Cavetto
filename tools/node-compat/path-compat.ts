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
  for(const api of [path.posix,path.win32]){
    const {parse,format}=api;
    api.parse=value=>{
      if(typeof value!=="string")invalid("path","string",value);
      return parse(value);
    };
    api.format=value=>{
      if(value===null||typeof value!=="object")invalid("pathObject","object",value);
      return format(value);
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
