// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {runSync} from "./command-provider.ts";
import {commandLine,decode,failure,normalize,signalName,type Options,type Result} from "./command-options";

export function spawnSync(file:string,args:string[]|Options=[],options:Options={}) {
  const self=file==="/cavetto";
  const requested=Array.isArray(args)?options:args;
  const stdio=requested?.stdio;
  let redirect:number|undefined;
  if(Array.isArray(stdio)){
    if(stdio.length!==3||stdio[0]!=="ignore"||stdio[2]!=="pipe"||!Number.isSafeInteger(stdio[1])||stdio[1]<3)
      throw failure("EACCES");
    redirect=stdio[1];
    options={...requested,stdio:"pipe"};
    if(!Array.isArray(args)) args=[];
  }
  const {argv,options:opts}=normalize(self?"cavetto":file,args,options,self);
  let result:Result;
  try {
    result=runSync(file,argv,opts,redirect);
  } catch(err) {
    result={error:(err as NodeJS.ErrnoException).code??"EIO"};
  }
  const pid=result.pid??0;
  const output=(encoded:string|undefined)=>{
    if(!pid) return undefined;
    if(opts.stdio==="ignore") return null;
    return decode(Buffer.from(encoded??"","base64"),opts.encoding);
  };
  const stdout=redirect===undefined?output(result.stdout):null;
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
