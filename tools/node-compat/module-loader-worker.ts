// Spec: docs/specs/node-compat.md
import {parentPort} from "./child-port.ts";

interface LoaderHooks {
  resolve?: (
    specifier: string,
    context: { conditions: string[]; importAttributes: Record<string, string>; parentURL: string },
    nextResolve: (specifier: string, context?: { importAttributes?: Record<string, string> }) => Promise<Resolved>,
  ) => Promise<Resolved> | Resolved;
  load?: (
    url: string,
    context: { format?: string; importAttributes: Record<string, string> },
    nextLoad: (url: string, context?: { format?: string; importAttributes?: Record<string, string> }) => Promise<Loaded>,
  ) => Promise<Loaded> | Loaded;
}

interface Resolved {
  url: string;
  format?: string;
  shortCircuit?: boolean;
}

interface Loaded {
  format: string;
  source: string | Uint8Array | ArrayBuffer | null;
  shortCircuit?: boolean;
}

interface Registration {
  url: string;
  hooks: LoaderHooks;
}

interface Request {
  id: number;
  op: "register" | "import";
  url?: string;
  data?: unknown;
  specifier?: string;
  parentURL?: string;
  attributes?: Record<string, string>;
  available?: string[];
}

const loads=new Map<string,Promise<Loaded>>();
const registrations: Registration[] = [];

function errorPayload(err: unknown): { name: string; message: string; code: string } {
  if (err instanceof Error) {
    const code =
      typeof (err as { code?: unknown }).code === "string"
        ? String((err as { code?: unknown }).code)
        : "ERR_UNKNOWN";
    return { name: err.name || "Error", message: err.message || String(err), code };
  }
  return { name: "Error", message: String(err), code: "ERR_UNKNOWN" };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isUint8Array(value: unknown): value is Uint8Array {
  if (value instanceof Uint8Array) return true;
  return ArrayBuffer.isView(value) && Object.prototype.toString.call(value) === "[object Uint8Array]";
}

function encodeSource(source: unknown): string | number[] | null {
  if (source === null || source === undefined) return null;
  if (typeof source === "string") return source;
  if (isUint8Array(source)) return Array.from(source);
  if (source instanceof ArrayBuffer) return Array.from(new Uint8Array(source));
  throw Object.assign(new TypeError("Load hook returned invalid source"), {
    code: "ERR_INVALID_RETURN_VALUE",
  });
}

function validateResolved(value: unknown): Resolved {
  if (!isRecord(value)) {
    throw Object.assign(new TypeError("Resolve hook must return an object"), {
      code: "ERR_INVALID_RETURN_VALUE",
    });
  }
  if (typeof value.url !== "string") {
    throw Object.assign(new TypeError("Resolve hook must return a url string"), {
      code: "ERR_INVALID_RETURN_VALUE",
    });
  }
  if (value.format !== undefined && typeof value.format !== "string") {
    throw Object.assign(new TypeError("Resolve hook format must be a string"), {
      code: "ERR_INVALID_RETURN_VALUE",
    });
  }
  if (value.shortCircuit !== undefined && typeof value.shortCircuit !== "boolean") {
    throw Object.assign(new TypeError("Resolve hook shortCircuit must be a boolean"), {
      code: "ERR_INVALID_RETURN_VALUE",
    });
  }
  return {
    url: value.url,
    ...(typeof value.format==="string"?{format:value.format}:{}),
    shortCircuit: value.shortCircuit===true,
  };
}

function validateLoaded(value: unknown): Loaded {
  if (!isRecord(value)) {
    throw Object.assign(new TypeError("Load hook must return an object"), {
      code: "ERR_INVALID_RETURN_VALUE",
    });
  }
  if (typeof value.format !== "string") {
    throw Object.assign(new TypeError("Load hook must return a format string"), {
      code: "ERR_INVALID_RETURN_VALUE",
    });
  }
  if (value.shortCircuit !== undefined && typeof value.shortCircuit !== "boolean") {
    throw Object.assign(new TypeError("Load hook shortCircuit must be a boolean"), {
      code: "ERR_INVALID_RETURN_VALUE",
    });
  }
  encodeSource(value.source);
  return {
    format: value.format,
    source: value.source as Loaded["source"],
    shortCircuit: value.shortCircuit===true,
  };
}

// Only bare names in the native registry can alias node: URLs. Prefix-only
// entries (such as node:sqlite) must not capture an npm package name.
const builtins=new Set((require("./builtin-registry.json") as {registered:string[]}).registered);
function fallbackResolve(specifier: string, parentURL: string, available: Set<string>): Resolved {
  if (builtins.has(specifier) && !specifier.startsWith("node:")) specifier="node:"+specifier;
  if (specifier.startsWith("node:")) {
    return { url: specifier, format: "builtin", shortCircuit: true };
  }
  if (specifier.startsWith("file:")) {
    const parsed = new URL(specifier);
    if (parsed.protocol !== "file:") {
      throw Object.assign(new TypeError(`Unsupported URL: ${specifier}`), {
        code: "ERR_UNSUPPORTED_ESM_URL_SCHEME",
      });
    }
    return { url: parsed.href, format: "module", shortCircuit: true };
  }
  const parsed = new URL(specifier, parentURL);
  if (available.has(parsed.href)) {
    return { url: parsed.href, format: "module", shortCircuit: true };
  }
  throw Object.assign(new Error(`Cannot resolve '${specifier}' from '${parentURL}'`), {
    code: "ERR_MODULE_NOT_FOUND",
  });
}

function fallbackLoad(url: string, available: Set<string>): Loaded {
  if (url.startsWith("node:")) return { format: "builtin", source: null, shortCircuit: true };
  if (available.has(url)) return { format: "module", source: null, shortCircuit: true };
  throw Object.assign(new Error(`Cannot load '${url}'`), {
    code: "ERR_MODULE_NOT_FOUND",
  });
}

// Each link must either delegate or explicitly terminate the chain.
async function chainResolve(specifier:string,parentURL:string,attributes:Record<string,string>,available:Set<string>):Promise<Resolved>{
  const walk=async(index:number,spec:string,attrs:Record<string,string>):Promise<Resolved>=>{
    if(index<0)return fallbackResolve(spec,parentURL,available);
    const resolve=registrations[index]?.hooks.resolve;
    if(!resolve)return walk(index-1,spec,attrs);
    let delegated=false;
    const result=validateResolved(await resolve(spec,{conditions:["node","import","module-sync","node-addons"],importAttributes:attrs,parentURL},(next,ctx)=>{
      delegated=true;
      return walk(index-1,next,ctx?.importAttributes??attrs);
    }));
    if(!delegated && !result.shortCircuit)throw Object.assign(new Error("Resolve hook did not continue the chain"),{code:"ERR_LOADER_CHAIN_INCOMPLETE"});
    return result;
  };
  return walk(registrations.length-1,specifier,attributes);
}

async function chainLoad(url:string,format:string|undefined,attributes:Record<string,string>,available:Set<string>):Promise<Loaded>{
  const walk=async(index:number,target:string,fmt:string|undefined,attrs:Record<string,string>):Promise<Loaded>=>{
    if(index<0)return fallbackLoad(target,available);
    const load=registrations[index]?.hooks.load;
    if(!load)return walk(index-1,target,fmt,attrs);
    let delegated=false;
    const result=validateLoaded(await load(target,{...(fmt?{format:fmt}:{}),importAttributes:attrs},(next,ctx)=>{
      delegated=true;
      return walk(index-1,next,ctx?.format??fmt,ctx?.importAttributes??attrs);
    }));
    if(!delegated && !result.shortCircuit)throw Object.assign(new Error("Load hook did not continue the chain"),{code:"ERR_LOADER_CHAIN_INCOMPLETE"});
    return result;
  };
  return walk(registrations.length-1,url,format,attributes);
}

async function handleRegister(req: Request): Promise<null> {
  if (typeof req.url !== "string") {
    throw Object.assign(new TypeError("register requires url string"), { code: "ERR_INVALID_ARG_TYPE" });
  }
  const entry = entries.get(req.url);
  if (!entry) {
    throw Object.assign(new TypeError(`No registered entry for '${req.url}'`), {
      code: "ERR_MODULE_NOT_FOUND",
    });
  }
  const hooks = entry() as LoaderHooks;
  if (!isRecord(hooks)) {
    throw Object.assign(new TypeError("Entry factory must return a hook record"), {
      code: "ERR_INVALID_RETURN_VALUE",
    });
  }
  const initialize = (hooks as { initialize?: unknown }).initialize;
  if (initialize !== undefined) {
    if (typeof initialize !== "function") {
      throw Object.assign(new TypeError("initialize must be a function"), {
        code: "ERR_INVALID_RETURN_VALUE",
      });
    }
    await (initialize as (data: unknown) => Promise<void> | void).call(hooks, req.data);

  }
  registrations.push({ url: req.url, hooks });
  return null;
}

async function handleImport(req: Request): Promise<{ url: string; format: string; source: string | number[] | null }> {
  if (typeof req.specifier !== "string" || typeof req.parentURL !== "string" || !isRecord(req.attributes) || !Array.isArray(req.available)) {
    throw Object.assign(new TypeError("import requires specifier, parentURL, attributes, available"), {
      code: "ERR_INVALID_ARG_TYPE",
    });
  }
  const attributes: Record<string, string> = Object.create(null);
  for (const [k, v] of Object.entries(req.attributes)) {
    if (typeof k !== "string" || typeof v !== "string") {
      throw Object.assign(new TypeError("attributes must map strings to strings"), {
        code: "ERR_INVALID_ARG_TYPE",
      });
    }
    attributes[k] = v;
  }
  const available = new Set<string>();
  for (const item of req.available) {
    if (typeof item === "string" && item.startsWith("file:")) {
      available.add(item);
    }
  }
  const resolved = await chainResolve(req.specifier, req.parentURL, attributes, available);
  let load=loads.get(resolved.url);
  if(!load){
    load=chainLoad(resolved.url, resolved.format, attributes, available);
    loads.set(resolved.url,load);
    load.catch(()=>loads.delete(resolved.url));
  }
  const loaded=await load;
  const encoded = encodeSource(loaded.source);
  return { url: resolved.url, format: loaded.format, source: encoded };
}

let entries: ReadonlyMap<string, () => unknown>;

export function startLoader(map: ReadonlyMap<string, () => unknown>): void {
  entries=map;
  parentPort.on("message", (raw: unknown) => {
    void (async () => {
      let request: Request | null = null;
      try {
        if (!isRecord(raw) || typeof raw.id !== "number" || typeof raw.op !== "string") {
          return;
        }
        request = raw as unknown as Request;
        let result: unknown = null;
        if (request.op === "register") result = await handleRegister(request);
        else if (request.op === "import") result = await handleImport(request);
        else {
          throw Object.assign(new TypeError(`Unsupported op: ${String((raw as { op?: unknown }).op)}`), {
            code: "ERR_INVALID_ARG_VALUE",
          });
        }
        parentPort.postMessage({ id: request.id, ok: true, result });
      } catch (err) {
        const id = isRecord(raw) && typeof raw.id === "number" ? raw.id : -1;
        parentPort.postMessage({ id, ok: false, error: errorPayload(err) });
      }
    })();
  });
}
