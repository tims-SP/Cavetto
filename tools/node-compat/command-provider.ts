// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {rpc,taskSync} from "./bridge.cjs";
import {entryEnvironment,failure,type Options,type Result} from "./command-options";

export function runSync(file:string,argv:string[],opts:Options,redirect?:number):Result {
  if(redirect!==undefined) taskSync("fs.fd.stat",[redirect]);
  const result:Result=file==="/cavetto"?rpc("entry_spawn_sync",argv,opts.timeout||5000,opts.maxBuffer??262144,entryEnvironment(opts))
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
  return result;
}
