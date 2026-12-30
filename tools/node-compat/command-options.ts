// Spec: docs/specs/node-compat.md
// The Rust host checks the complete argv against its grant after conversion.
import {Buffer} from "node:buffer";

export type Options = {
  env?:NodeJS.ProcessEnv;
  timeout?:number;
  maxBuffer?:number;
  signal?:AbortSignal;
  killSignal?:string|number;
  encoding?:BufferEncoding | "buffer" | null;
  stdio?:"ignore" | "pipe" | ["ignore",number,"pipe"] | ["ignore","ignore","ignore","ipc"];
  shell?:false;
  detached?:boolean;
};
export type Result = {
  pid?:number;
  error?:string;
  code?:number|null;
  signal?:number|null;
  stdout?:string;
  stderr?:string;
  overflow?:"stdout"|"stderr";
};

export function failure(code:string) {
  return Object.assign(new Error("Child process "+code),{code});
}
function invalid(name:string,code="ERR_INVALID_ARG_TYPE"):never {
  throw Object.assign(new TypeError("Invalid "+name+" argument"),{code});
}
function noNull(value:string,name:string) {
  if(value.includes("\0")) invalid(name,"ERR_INVALID_ARG_VALUE");
  return value;
}
export function entryEnvironment(options:Options) {
  const env=options.env??process.env;
  const entries=Object.entries(env).filter(([,value])=>value!==undefined);
  return Object.fromEntries(entries.map(([key,value])=>[noNull(key,"env"),noNull(String(value),"env")]));
}
export function normalize(file:string,args:string[]|Options,options:Options,entry=false,asyncLaunch=false) {
  if(typeof file!=="string") invalid("file");
  if(!file) invalid("file","ERR_INVALID_ARG_VALUE");
  noNull(file,"file");
  if(!Array.isArray(args)) {
    if(args!=null) options=args;
    args=[];
  }
  if(options==null) options={};
  if(typeof options!=="object" || Array.isArray(options)) invalid("options");
  const argv=Array.from(args,(arg,index)=>noNull(String(arg),"args["+index+"]"));
  const {timeout,maxBuffer,encoding,signal,stdio,shell}=options;
  for(const value of [timeout,maxBuffer]) {
    if(value!=null && (!Number.isSafeInteger(value) || value<0)) {
      throw Object.assign(new RangeError("Invalid child process limit"),{code:"ERR_OUT_OF_RANGE"});
    }
  }
  if(signal!==undefined && !(signal instanceof AbortSignal)) invalid("options.signal");
  if(encoding && encoding!=="buffer" && !Buffer.isEncoding(encoding)) throw failure("ERR_UNKNOWN_ENCODING");
  const entryIpc=asyncLaunch && entry && Array.isArray(stdio) && stdio.length===4 && stdio[0]==="ignore" && stdio[1]==="ignore" && stdio[2]==="ignore" && stdio[3]==="ipc";
  const deniedPath=!/^[a-zA-Z0-9_.-]+$/.test(file);
  if((deniedPath && !asyncLaunch) || shell || (stdio!=null && stdio!=="pipe" && stdio!=="ignore" && !entryIpc)) throw failure("EACCES");
  const allowed=["timeout","maxBuffer","encoding","signal","stdio","shell"];
  if(asyncLaunch) allowed.push("killSignal");
  if(entry) {
    allowed.push("env");
    if(entryIpc) allowed.push("detached");
    if(options.env!=null && typeof options.env!=="object") invalid("options.env");
    if(options.detached!=null && typeof options.detached!=="boolean") invalid("options.detached");
  }
  if(Object.keys(options).some(key=>!allowed.includes(key))) throw failure("EACCES");
  return {file,argv,options,entryIpc,deniedPath};
}

// exec accepts simple command lines. Quotes and escapes group literal argv
// entries. Shell features never run or expand in the application or the host.
export function commandLine(command:string) {
  if(typeof command!=="string") invalid("command");
  noNull(command,"command");
  const words:string[]=[];
  let quote="",word="",started=false,escaped=false;
  for(const ch of command) {
    if(escaped) {word+=ch;escaped=false;continue;}
    if(ch==="\\" && quote!=="'") {escaped=true;started=true;continue;}
    if(quote && quote===ch) {quote="";continue;}
    if(!quote && (ch==="'" || ch==='"')) {quote=ch;started=true;continue;}
    if(!quote && (ch===" " || ch==="\t")) {
      if(started) words.push(word);
      word="";started=false;continue;
    }
    if((quote!=="'" && /[$`]/.test(ch)) || (!quote && /[;&|<>*?~()\[\]#\r\n]/.test(ch))) throw failure("EACCES");
    word+=ch;started=true;
  }
  if(quote || escaped) invalid("command","ERR_INVALID_ARG_VALUE");
  if(started) words.push(word);
  const file=words.shift();
  if(!file) invalid("command","ERR_INVALID_ARG_VALUE");
  return {file,args:words};
}

export function decode(data:Buffer,encoding:Options["encoding"]) {
  return encoding && encoding!=="buffer" ? data.toString(encoding) : data;
}
export function signalName(signal:number|null|undefined) {
  if(!signal) return null;
  const signals:Record<string,number>=require("./linux-constants.json").os.signals;
  return Object.keys(signals).find(name=>signals[name]===signal) ?? null;
}
