// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {rpc} from "./bridge.cjs";
import {commandLine,decode,failure,normalize,signalName,type Options,type Result} from "./command-options";

export function spawnSync(file:string,args:string[]|Options=[],options:Options={}) {
  const {argv,options:opts}=normalize(file,args,options);
  let result:Result;
  try {
    result=rpc("child_spawn_sync",file,argv,opts.timeout||5000,opts.maxBuffer??262144);
  } catch(err) {
    result={error:(err as NodeJS.ErrnoException).code??"EIO"};
  }
  const pid=result.pid??0;
  const output=(encoded:string|undefined)=>{
    if(!pid) return undefined;
    if(opts.stdio==="ignore") return null;
    return decode(Buffer.from(encoded??"","base64"),opts.encoding);
  };
  const stdout=output(result.stdout);
  const stderr=output(result.stderr);
  const signal=signalName(result.signal);
  const status=result.code??null;
  const response={status,signal,output:pid?[null,stdout,stderr]:null,pid,stdout,stderr};
  if(!result.error) return response;
  const code=result.error==="ERR_CHILD_PROCESS_STDIO_MAXBUFFER"?"ENOBUFS":result.error;
  const error=Object.assign(failure(code),{syscall:"spawnSync "+file,path:file,spawnargs:argv});
  return {...response,error};
}
export function execFileSync(file:string,args:string[]|Options=[],options:Options={}) {
  const result=spawnSync(file,args,options);
  if("error" in result) {
    const {error,...details}=result;
    throw Object.assign(error,details);
  }
  if(result.status!==0) throw Object.assign(new Error("Command failed: "+file),result);
  return result.stdout;
}
export function execSync(command:string,options:Options={}) {
  const {file,args}=commandLine(command);
  return execFileSync(file,args,options);
}
