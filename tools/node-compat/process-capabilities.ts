// Spec: docs/specs/node-compat.md
import {allowedNodeEnvironmentFlags as flags} from "./linux-constants.json";

// This is the public Node 24 query table. The embedded host does not execute
// command-line options supplied in the application's environment.
const canonical = new Set(flags);
const unprefixed = new Set(flags.map(flag=>flag.replace(/^--?/,"")));
class NodeEnvironmentFlagsSet extends Set<string> {
  constructor() {
    super();
    // Node exposes all three iterators as the same function, even after freezing.
    Object.defineProperties(this, {
      keys: {value: this.values},
      [Symbol.iterator]: {value: this.values},
    });
  }
  override add() { return this; }
  override clear() {}
  override delete() { return false; }
  override has(value:unknown) {
    if(typeof value!=="string") return false;
    const flag=value.replaceAll("_","-");
    return flag.startsWith("-") ? canonical.has(flag.split("=",1)[0]!) : unprefixed.has(flag);
  }
  override get size() { return flags.length; }
  override entries() { return canonical.entries(); }
  override values() { return canonical.values(); }
  override forEach(callback:(value:string,key:string,flags:Set<string>)=>void, thisArg:unknown=undefined) {
    for(const flag of flags) Reflect.apply(callback,thisArg,[flag,flag,this]);
  }
}
Object.defineProperty(NodeEnvironmentFlagsSet,"name",{value:"NodeEnvironmentFlagsSet"});

export function installCapabilities(proc:NodeJS.Process, arch:string, names:string[]) {
  const config=Object.freeze({
    target_defaults:Object.freeze({}),
    variables:Object.freeze({
      target_arch:arch, node_use_openssl:false, node_use_amaro:false, node_use_node_code_cache:false,
      node_shared:false, node_engine:"spidermonkey", cavetto_tls:"rustls",
    }),
  });
  const loaded=names.map(name=>"NativeModule "+name.replace(/^node:/,""));
  const publish=(value:unknown)=>Object.defineProperty(proc,"allowedNodeEnvironmentFlags",{
    enumerable:true,configurable:true,writable:true,value,
  });
  Object.defineProperties(proc,{
    config:{enumerable:true,configurable:true,value:config},
    moduleLoadList:{enumerable:true,configurable:true,value:loaded},
    allowedNodeEnvironmentFlags:{
      enumerable:true,configurable:true,
      get() {
        const value=Object.freeze(new NodeEnvironmentFlagsSet());
        publish(value);
        return value;
      },
      set:publish,
    },
  });
}
