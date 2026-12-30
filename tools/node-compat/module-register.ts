// Spec: docs/specs/node-compat.md
// Hook factories are installed by the host build, never from application text.
import {rpc} from "./bridge.cjs";
import {fileURLToPath} from "./url-helpers.ts";
import {createRequire} from "./module.ts";
import {mainURLs} from "./module-main.ts";
import {moduleError} from "./module-errors.ts";
import {tracingChannel} from "./diagnostics.ts";
import {markNamespace} from "./namespace-brand.ts";
import type {Worker} from "./worker-threads.ts";

type Options={parentURL?:string|URL,data?:unknown,transferList?:readonly unknown[]};
type Loaded={url:string,format:string,source:string|number[]|null};
type Failure={name:string,message:string,code:string};
type Reply={id:number,ok:true,result:Loaded}|{id:number,ok:false,error:Failure};
type Pending={resolve:(result:Loaded)=>void,reject:(error:unknown)=>void};
const pending=new Map<number,Pending>();
const namespaces=new Map<string,object>();
let loader:Worker|undefined;
let starting=false;
let sequence=0;

function failure(error:Failure){
  const Kind=error.name==="TypeError"?TypeError:error.name==="RangeError"?RangeError:Error;
  return Object.assign(new Kind(error.message),{name:error.name,code:error.code});
}
function resetLoader(worker:Worker,error:unknown){
  if(loader!==worker)return;
  loader=undefined;
  for(const task of pending.values())task.reject(error);
  pending.clear();
}
function start():Worker{
  if(loader)return loader;
  // Worker construction publishes diagnostics synchronously. Do not start
  // overlapping loader generations from a subscriber in that publication.
  if(starting)throw moduleError("ERR_WORKER_INIT_FAILED","Loader initialization is already in progress");
  starting=true;
  try {return createLoader();}
  finally {starting=false;}
}
function createLoader():Worker{
  const {Worker}=require("./worker-threads.ts") as typeof import("./worker-threads.ts");
  const worker=new Worker("cavetto:module-hooks",{name:"InternalLoaderWorker"});
  worker.unref();
  worker.on("message",(reply:Reply)=>{
    if(loader!==worker)return;
    const match=pending.get(reply.id);
    if(!match)return;
    pending.delete(reply.id);
    if(reply.ok)match.resolve(reply.result);
    else match.reject(failure(reply.error));
    if(!pending.size)worker.unref();
  });
  const reset=(error:Error)=>resetLoader(worker,error);
  worker.on("error",reset);
  worker.on("exit",()=>reset(moduleError("ERR_WORKER_INIT_FAILED","Loader exited")));
  loader=worker;
  return worker;
}

export function register(specifier:string|URL,parentURL:string|URL|Options|undefined=undefined,options?:Options){
  if(parentURL && typeof parentURL==="object" && !(parentURL instanceof URL)){
    options=parentURL;
    parentURL=options.parentURL;
  }
  const url=new URL(String(specifier),String(parentURL??"data:")).href;
  const data=options?.data;
  const transferList=options?.transferList;
  const worker=start();
  const id=++sequence;
  worker.postMessage({op:"register",id,url,...(data===undefined?{}:{data})},transferList);
  let reply:Reply;
  try {reply=rpc("worker_loader_wait",worker.threadId,id);}
  catch(error){
    // A failed synchronous wait leaves deferred replies behind. Reject
    // pending imports now, before another registration can reuse this worker.
    resetLoader(worker,error);
    try {void worker.terminate();}
    finally {throw error;}
  }
  if(!reply.ok)throw failure(reply.error);
}

function namespace(record:Loaded,attributes:Record<string,string>){
  const {url,format,source}=record;
  if(format==="json" && attributes.type!=="json"){
    throw moduleError("ERR_IMPORT_ATTRIBUTE_MISSING",'Module "'+url+'" needs an import attribute of "type: json"');
  }
  if(attributes.type!==undefined && (format!=="json"||attributes.type!=="json")){
    throw moduleError("ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE","Incompatible import type");
  }
  const known=namespaces.get(url);
  if(known)return known;
  const ns=Object.create(null) as Record<string,unknown>;
  Object.defineProperty(ns,Symbol.toStringTag,{value:"Module"});
  if(format==="json" && source!==null){
    const text=typeof source==="string"?source:new TextDecoder().decode(new Uint8Array(source));
    ns.default=JSON.parse(text.replace(/^\uFEFF/,""));
  }else if(format==="builtin" && url.startsWith("node:")){
    const value=process.getBuiltinModule(url);
    if(!value)throw moduleError("ERR_UNKNOWN_BUILTIN_MODULE",url);
    Object.assign(ns,value,{default:value});
  }else if(format==="module" && source===null && mainURLs().includes(url)){
    Object.assign(ns,createRequire("/app/index.js")(fileURLToPath(url)));
  }else throw moduleError("ERR_UNKNOWN_MODULE_FORMAT","Only prepackaged code and JSON may be loaded");
  Object.freeze(ns);
  markNamespace(ns);
  namespaces.set(url,ns);
  return ns;
}

async function loadModule(parentURL:string,specifier:string,options?:{with?:Record<string,string>}){
  // An attribute getter can synchronously register hooks and retire the
  // current worker. Select the worker only after reading all user options.
  const attributes={...options?.with};
  const available=mainURLs();
  const worker=start();
  const id=++sequence;
  const result=await new Promise<Loaded>((resolve,reject)=>{
    pending.set(id,{resolve,reject});
    try {
      worker.ref();
      worker.postMessage({op:"import",id,parentURL,specifier,attributes,available});
    }catch(error){
      pending.delete(id);
      reject(error);
      if(loader===worker && !pending.size)worker.unref();
    }
  });
  return namespace(result,attributes);
}

const moduleImportChannel=tracingChannel("module.import");

export function importModule(parentURL:string,specifier:unknown,options?:{with?:Record<string,string>}){
  let url:string;
  try {url=`${specifier}`;} catch(error){return Promise.reject(error);}
  if(!moduleImportChannel.hasSubscribers)return loadModule(parentURL,url,options);
  const context=Object.assign(Object.create(null),{parentURL,url});
  return moduleImportChannel.tracePromise(()=>loadModule(parentURL,url,options),context);
}
