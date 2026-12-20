// Spec: docs/specs/node-compat.md
// Workers may re-enter only the host-approved application. They have no
// command registry, file descriptor table or main-thread bridge.
import {control} from "./worker-control.ts";
import {entryEnvironment,type Options,type Result} from "./command-options";

export function runSync(file:string,argv:string[],opts:Options,redirect?:number):Result {
  if(file!=="/cavetto" || redirect!==undefined) return {error:"EACCES"};
  return control("entry_spawn_sync",JSON.stringify([
    argv,opts.timeout||5000,opts.maxBuffer??262144,entryEnvironment(opts),
  ]));
}
