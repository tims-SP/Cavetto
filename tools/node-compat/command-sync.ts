// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {rpc,taskSync} from "./bridge.cjs";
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
  const {argv,options:opts}=normalize(self?"cavetto":file,args,options);
  let result:Result;
  try {
    if(redirect!==undefined) taskSync("fs.fd.stat",[redirect]);
    result=self?rpc("entry_spawn_sync",argv,opts.timeout||5000,opts.maxBuffer??262144)
      :rpc("child_spawn_sync",file,argv,opts.timeout||5000,opts.maxBuffer??262144);
    // The child never inherits an app descriptor. Deliver to the still
    // authorized file only after its process and output checks complete.
    if(redirect!==undefined && !result.error) {
      const bytes=Buffer.from(result.stdout??"","base64");
      let offset=0;
      while(offset<bytes.length) {
        const written:number=taskSync("fs.fd.write",[redirect,null],bytes.subarray(offset));
        if(!written) throw failure("EIO");
        offset+=written;
      }
      taskSync("fs.fd.sync",[redirect]);
    }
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
