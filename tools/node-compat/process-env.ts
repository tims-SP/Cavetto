// Spec: docs/specs/node-compat.md
// A private snapshot until a Worker opts into the application's shared store.
// No operation reads or changes the host process environment.
type Entries=[string,string][];
type Query=["keys"]|["snapshot"]|["get"|"delete",string]|["set",string,string];
type Access=(query:Query)=>unknown;
const stores=new WeakMap<object,{share:(init:(entries:Entries)=>Access)=>void;snapshot:()=>Entries}>();
export const SHARE_ENV=Symbol.for("nodejs.worker_threads.SHARE_ENV");

export function environment(values:Record<string,string>,access?:Access) {
  const env=Object.fromEntries(Object.entries(values));
  const get=(key:string)=>access!(["get",key]) as string|null;
  const descriptor=(value:string)=>({value,writable:true,enumerable:true,configurable:true});
  function set(key:PropertyKey,value:unknown) {
    if(typeof key==="symbol" || typeof value==="symbol") throw new TypeError("Cannot convert a Symbol value to a string");
    const name=String(key).split("\0",1)[0]!;
    const text=String(value).split("\0",1)[0]!;
    if(name && !name.includes("=")) {
      if(access) access(["set",name,text]);
      else Object.defineProperty(env,name,descriptor(text));
    }
    return true;
  }
  const lookup=(name:string|symbol)=>typeof name==="string" ? name.split("\0",1)[0]! : name;
  const proxy=new Proxy(env,{
    set:(_,key,value)=>set(key,value),
    get(target,key,receiver) {
      const name=lookup(key);
      if(!access || typeof name==="symbol") return Reflect.get(target,name,receiver);
      const parent=Reflect.getPrototypeOf(target);
      return get(name) ?? (parent ? Reflect.get(parent,name,receiver) : undefined);
    },
    has(target,key) {
      const name=lookup(key);
      if(!access || typeof name==="symbol") return Reflect.has(target,name);
      const parent=Reflect.getPrototypeOf(target);
      return get(name)!==null || (parent!==null && Reflect.has(parent,name));
    },
    getOwnPropertyDescriptor(target,key) {
      if(!access || typeof key==="symbol") return Reflect.getOwnPropertyDescriptor(target,key);
      const value=get(key);
      return value===null ? undefined : descriptor(value);
    },
    ownKeys:target=>access ? access(["keys"]) as string[] : Reflect.ownKeys(target),
    deleteProperty(target,key) {
      const name=lookup(key);
      if(!access || typeof name==="symbol") return Reflect.deleteProperty(target,name);
      access(["delete",name]);
      return true;
    },
    preventExtensions:()=>false,
    defineProperty(_,key,descriptor) {
      if (!Object.hasOwn(descriptor,"value") || !descriptor.configurable || !descriptor.writable || !descriptor.enumerable) {
        const accessor = Object.hasOwn(descriptor,"get") || Object.hasOwn(descriptor,"set");
        const message = accessor ? "'process.env' does not accept an accessor(getter/setter) descriptor" :
          "'process.env' only accepts a configurable, writable, and enumerable data descriptor";
        throw Object.assign(new TypeError(message),{code:"ERR_INVALID_OBJECT_DEFINE_PROPERTY"});
      }
      return set(key,descriptor.value);
    },
  });
  stores.set(proxy,{
    share(init) {
      if(access) return;
      access=init(Object.entries(env));
      for(const key of Object.keys(env)) delete env[key];
    },
    snapshot:()=>access ? access(["snapshot"]) as Entries : Object.entries(env),
  });
  return proxy;
}

export function workerEnvironment(options:unknown,rpc:(op:string,...args:unknown[])=>unknown):Entries|null {
  const store=stores.get(process.env);
  if(options===SHARE_ENV) {
    if(!store) throw Object.assign(Error("Cannot share a replaced environment"),{code:"EINVAL"});
    store.share(entries=>{
      rpc("worker_env","init",entries);
      return request=>rpc("worker_env",...request);
    });
    return null;
  }
  if(options==null && store) return store.snapshot();
  const source=options??process.env;
  if(typeof source!=="object") {
    const value=typeof source==="string" ? "'"+source+"'" : String(source)+(typeof source==="bigint"?"n":"");
    throw Object.assign(new TypeError('The "options.env" property must be of type object or one of undefined, null, or worker_threads.SHARE_ENV. Received type '+typeof source+' ('+value+')'),{code:"ERR_INVALID_ARG_TYPE"});
  }
  return Object.entries(source).map(([key,value])=>[key,`${value}`]);
}
