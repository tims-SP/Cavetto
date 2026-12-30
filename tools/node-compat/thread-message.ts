// Spec: docs/specs/node-compat.md
// Reject non-JSON data rather than silently dropping properties or converting NaNs.
import {DomError} from "./dom-exception";
import {isTransferSignal,requireTransfer} from "./signal-transfer.ts";
import {
  isWorkerKey,workerErrorName,workerKeyId,type Startup,type WorkerError,type WorkerGraph,type WorkerMessage,
} from "./worker-data.ts";
import {requireFileTransfer} from "./file-transfer.ts";
import {checkTransfer,checkClone} from "./clone-policy";
export function encodeMessage(value: unknown, transfer: readonly unknown[] = []): string {
  const fail = () => Object.assign(new TypeError("Worker messages require JSON-compatible data"), {
    name: "DataCloneError", code: "ERR_WORKER_UNSUPPORTED_DATA",
  });
  checkTransfer(transfer);
  if (transfer.length > 0) throw fail();
  const seen = new Set<object>();
  function visit(item: unknown, depth: number) {
    checkClone(item);
    if (depth > 64) throw fail();
    if (item === null || typeof item === "boolean" || typeof item === "string") return;
    if (typeof item === "number" && Number.isFinite(item)) return;
    if (typeof item !== "object" || seen.has(item)) throw fail();
    requireFileTransfer(item);
    requireTransfer(item);
    if (!Array.isArray(item) && ![null, Object.prototype].includes(Object.getPrototypeOf(item))) throw fail();
    seen.add(item);
    for (const child of Object.values(item)) visit(child, depth + 1);
  }
  visit(value, 0);
  const text = JSON.stringify(value);
  if (text.length > 65536) throw fail();
  return text;
}

// Ordinary Worker ⇄ parentPort messages use SpiderMonkey's structured clone.
// The service and loader protocols above deliberately remain bounded JSON.
const nativeMap = Map;
const nativeSet = Set;
const mapSize = Object.getOwnPropertyDescriptor(Map.prototype,"size")!.get!;
const setSize = Object.getOwnPropertyDescriptor(Set.prototype,"size")!.get!;
const eachMap = Map.prototype.forEach;
const eachSet = Set.prototype.forEach;
const nativeObject = Object;
const errorBrand = (Error as ErrorConstructor & {isError?:(value:unknown)=>boolean}).isError;
const errorStack = Object.getOwnPropertyDescriptor(Error.prototype,"stack")?.get;
const descriptor = Object.getOwnPropertyDescriptor, hasOwn = Object.hasOwn;
function errorField(value:object,key:string) {
  const field = descriptor(value,key);
  if (field && !hasOwn(field,"value")) unsupported();
  return field;
}
const boxes = [Boolean,Number,String,BigInt].map(Type => ({Type,unbox:Type.prototype.valueOf}));
const nativeDate = Date;
const dateTime = Date.prototype.getTime;
const nativeRegExp = RegExp;
const patternSource = Object.getOwnPropertyDescriptor(nativeRegExp.prototype, "source")!.get!;
const patternFlags = Object.entries({
  hasIndices:"d", global:"g", ignoreCase:"i", multiline:"m",
  dotAll:"s", unicode:"u", unicodeSets:"v", sticky:"y",
}).map(([property,flag]) => ({flag,read:Object.getOwnPropertyDescriptor(nativeRegExp.prototype,property)?.get}));
const maxBufferSize = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,"maxByteLength")?.get;
const bufferSize = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength")!.get!;
const viewBuffer = Object.getOwnPropertyDescriptor(DataView.prototype, "buffer")!.get!;
const typedBuffer = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), "buffer")!.get!;

export function workerMessageError(cause?:unknown) {
  return new DomError("Unable to deserialize worker message",
    cause === undefined ? "DataCloneError" : {name:"DataCloneError",cause});
}

function unsupported():never {
  throw new DomError("Unsupported or oversized worker message","DataCloneError");
}

export type WorkerTransfer = Iterable<unknown> | {transfer?:Iterable<unknown>} | null;

// MessagePort accepts a direct iterable before considering options.transfer.
// Read each iterator getter once and stop at the caller's own transfer cap.
export function* transferItems(input:WorkerTransfer,source?:object):Generator<unknown> {
  if (input == null) return;
  function invalidList(name:string):never {
    throw Object.assign(new TypeError("Optional "+name+" argument must be an iterable"),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if (typeof input !== "object" && typeof input !== "function") invalidList("transferList");
  let list:unknown = input;
  for (let pass=0; pass<2; pass++) {
    if (Array.isArray(list)) {
      const length = list.length;
      for (let index=0; index<length; index++) yield check(list[index]);
      return;
    }
    if (list && (typeof list === "object" || typeof list === "function")) {
      const iterate = (list as Iterable<unknown>)[Symbol.iterator];
      if (typeof iterate === "function") {
        const items:Iterable<unknown> = {[Symbol.iterator]:()=>Reflect.apply(iterate,list,[])};
        for (const item of items) yield check(item);
        return;
      }
    }
    if (pass) invalidList("options.transfer");
    list = (input as {transfer?:unknown}).transfer;
    if (list === undefined) return;
  }
  function check(item:unknown) {
    if (source && item === source) throw new DomError("Transfer list contains source port","DataCloneError");
    return item;
  }
}
const NativeBuffer = ArrayBuffer;
const Shared = typeof SharedArrayBuffer==="function" ? SharedArrayBuffer : undefined;
const sharedSize = Shared && (Object.getOwnPropertyDescriptor(Shared.prototype,"maxByteLength")?.get ??
  Object.getOwnPropertyDescriptor(Shared.prototype,"byteLength")!.get!);
const Bytes = Uint8Array;

// Separate native buffers from handles before selecting a transport. Only
// the port and startup packets support both in a single admission.
export function workerTransfers(input:WorkerTransfer, startup=false) {
  const buffers:ArrayBuffer[] = [], handles:unknown[] = [];
  if (startup && !Array.isArray(input)) unsupported();
  const seen = new nativeSet<unknown>();
  for (const item of transferItems(input)) {
    // Transferable signals have a local follower, never a Worker ticket.
    if (seen.size >= 128 || seen.has(item) || isTransferSignal(item)) unsupported();
    seen.add(item);
    if (item instanceof NativeBuffer) buffers.push(item);
    else handles.push(item);
  }
  validateWorkerBuffers(buffers,startup);
  return {buffers,handles};
}

export function validateWorkerBuffers(buffers:readonly ArrayBuffer[], startup=false) {
  if (!buffers.length) return;
  checkTransfer(buffers);
  let budget = startup ? 262_144 : 65_536;
  for (const buffer of buffers) {
    try {
      budget -= (maxBufferSize ?? bufferSize).call(buffer);
      new Bytes(buffer,0,0);
    } catch { unsupported(); }
    if (budget < 0) unsupported();
  }
}

type StartupPolicy = {
  slots:number; bytes:number; metadata:number; environment:Map<unknown,unknown>;
  portQueues:unknown[][]|undefined;
  queueErrors:WorkerError[]|undefined;
  lease(value:object):object|undefined;
};

// A single SpiderMonkey packet carries the whole startup graph. Native
// resources stay in the existing ticket and key channels. Fresh, unforgeable
// object identities inside the packet retain aliases to those resources.
export function packWorkerStartup(
  input:unknown, environment:Map<unknown,unknown>, transfers:readonly object[]=[], portQueues?:unknown[][],
) {
  const markers=new nativeMap<object,object>();
  for (const handle of transfers) markers.set(handle,{});
  const ids:number[]=[];
  const policy:StartupPolicy = {
    slots:transfers.length, bytes:0, metadata:0, environment, portQueues, queueErrors:undefined,
    lease(value) {
      const ticket=markers.get(value);
      if (ticket) return ticket;
      const key=workerKeyId(value);
      if (key===undefined) return;
      if (ids.length>=128) unsupported();
      const marker={};
      markers.set(value,marker);
      ids.push(key);
      return marker;
    },
  };
  const value=prepareWorkerMessage(input,65_536,policy);
  const data:Startup={startup:transfers.length,metadata:policy.metadata};
  const graph = {value,markers:[...markers.values()],...(policy.queueErrors ? {queueErrors:policy.queueErrors} : {})};
  return {data,ids,buffers:[...transfers,graph]};
}

// Runtime port offers use ordinary message policy. In particular the
// presence of a ticket cannot enable startup keys or shared memory.
export function packPortMessage(input:unknown,ports:readonly object[]):WorkerGraph {
  const markers = new nativeMap<object,object>();
  for (const port of ports) markers.set(port,{});
  const value = packOrdinaryMessage(input,65_536,markers);
  return {value,markers:[...markers.values()]};
}

export function packOrdinaryMessage(
  input:unknown,remaining=65_536,ports?:ReadonlyMap<object,object>,
):WorkerMessage {
  const records:WorkerError[] = [];
  const value = prepareWorkerMessage(input,remaining,undefined,ports,records);
  return records.length ? [value,records] : [value];
}

function prepareWorkerMessage(
  input:unknown,remaining:number,startup?:StartupPolicy,ports?:ReadonlyMap<object,object>,records?:WorkerError[],
):unknown {
  const seen = new nativeMap<object,unknown>();
  let left = Math.min(remaining,65_536);
  let copyingEnvironment = false;
  function charge(size:number) {
    if (size > left) unsupported();
    left -= size;
  }
  function chargeString(value:string) {
    if (value.length > left) unsupported();
    charge(startup ? JSON.stringify(value).length : value.length);
  }
  function collection(value:object, size:() => number, bytesPerEntry:number) {
    // Intrinsic size checks only the internal slot. Iteration must stay
    // outside this catch so exceptions from nested user getters propagate.
    let count:number;
    try { count = size.call(value); }
    catch { return unsupported(); }
    if (count * bytesPerEntry > left) unsupported();
  }
  function binary(buffer:object) {
    if (!startup && seen.has(buffer)) return;
    const shared = startup && Shared && buffer instanceof Shared;
    if (shared ? copyingEnvironment : !(buffer instanceof NativeBuffer)) unsupported();
    // Ordinary messages charge each backing once. Startup retains the
    // original per-view slot and backing budget, including shared memory.
    let size:number;
    try {
      size = shared ? sharedSize!.call(buffer) : (maxBufferSize ?? bufferSize).call(buffer);
      // A detached zero-length buffer and a live empty buffer are distinct.
      new Bytes(buffer as ArrayBuffer,0,0);
    } catch { return unsupported(); }
    if (startup) {
      if (++startup.slots > 128 || (startup.bytes += size) > 262_144) unsupported();
    } else {
      charge(size);
      seen.set(buffer,buffer);
    }
  }
  function visit(value:unknown, depth:number):unknown {
    if (depth > (startup ? 50 : 64)) unsupported();
    charge(8);
    if (value == null || typeof value === "boolean" || typeof value === "number") return value;
    if (typeof value === "string") {
      chargeString(value);
      return value;
    }
    if (typeof value === "bigint") {
      // Bound conversion before asking for the size of a potentially huge integer.
      if (BigInt.asIntN(left * 8, value) !== value) unsupported();
      charge(Math.ceil(value.toString(16).length / 2));
      return value;
    }
    if (typeof value !== "object") unsupported();
    checkClone(value);
    if (seen.has(value)) return seen.get(value);
    const lease = startup?.lease(value) ?? ports?.get(value);
    if (lease) {
      if (copyingEnvironment) unsupported();
      seen.set(value,lease);
      return lease;
    }
    requireFileTransfer(value);
    requireTransfer(value);
    if (!startup && isWorkerKey(value)) unsupported();
    if (errorBrand?.(value)) {
      // A native Error carries an engine-owned SavedFrame chain. Transport
      // only a bounded snapshot of built-ins, never that hidden graph.
      if (!records) unsupported();
      const name = workerErrorName(value);
      const suppliedName = errorField(value,"name");
      if (!name || (suppliedName && suppliedName.value !== name)) unsupported();
      const message:unknown = errorField(value,"message")?.value;
      const cause = errorField(value,"cause");
      const aggregate:unknown = name === "AggregateError" ? errorField(value,"errors")?.value : undefined;
      if (name === "AggregateError" && !Array.isArray(aggregate)) unsupported();
      const suppliedStack = errorField(value,"stack");
      const stack:unknown = suppliedStack ? suppliedStack.value : errorStack?.call(value);
      if (message !== undefined && typeof message !== "string") unsupported();
      if (stack !== undefined && typeof stack !== "string") unsupported();
      // Account for the table slot, record fields and all text. cause and
      // errors use the same node, transfer and depth limits as the payload.
      charge(64);
      chargeString(name);
      if (message !== undefined) chargeString(message);
      if (stack !== undefined) chargeString(stack);
      const record:WorkerError = {name,message,stack,hasCause:!!cause,cause:undefined,errors:undefined};
      if (startup) for (const key of Object.keys(record)) charge(JSON.stringify(key).length + 4);
      seen.set(value,record);
      records.push(record);
      if (cause) record.cause = visit(cause.value,depth+1);
      if (aggregate) record.errors = visit(aggregate,depth+1);
      return record;
    }
    if (value instanceof NativeBuffer || (startup && Shared && value instanceof Shared)) {
      binary(value);
      seen.set(value,value);
      return value;
    }
    if (ArrayBuffer.isView(value)) {
      let backing:object;
      try { backing = (value instanceof DataView ? viewBuffer : typedBuffer).call(value); }
      catch { return unsupported(); }
      binary(backing);
      seen.set(value,value);
      return value;
    }
    if (value instanceof nativeDate) {
      // Validate the internal slot instead of handing a prototype lookalike
      // with unchecked enumerable getters to the native clone writer.
      let date:Date;
      try { date = new nativeDate(dateTime.call(value)); }
      catch { return unsupported(); }
      seen.set(value,date);
      return date;
    }
    if (value instanceof nativeRegExp) {
      // Read internal slots only. A later getter in the graph can recompile
      // the original pattern after this entry has consumed its budget.
      let source:string;
      try { source = patternSource.call(value); }
      catch { return unsupported(); }
      chargeString(source);
      let flags = "";
      for (const {read,flag} of patternFlags) if (read?.call(value)) flags += flag;
      charge(flags.length);
      const copy = new nativeRegExp(source,flags);
      seen.set(value,copy);
      return copy;
    }
    if (value instanceof nativeMap) {
      collection(value,mapSize,16);
      const copy = new nativeMap<unknown,unknown>();
      seen.set(value,copy);
      eachMap.call(value, (item:unknown,key:unknown) => {
        copy.set(visit(key,depth + 1),visit(item,depth + 1));
      });
      return copy;
    }
    if (value instanceof nativeSet) {
      collection(value,setSize,8);
      const copy = new nativeSet<unknown>();
      seen.set(value,copy);
      eachSet.call(value, (item:unknown) => copy.add(visit(item,depth + 1)));
      return copy;
    }
    // Materialize own enumerable values once, before crossing the native
    // boundary. Getters cannot substitute unchecked values on a second read.
    let copy:object;
    let arrayLength:number|undefined;
    if (Array.isArray(value)) {
      const length=value.length;
      if (!Number.isInteger(length) || length<0 || length>65_536) unsupported();
      if (startup) charge(length);
      arrayLength=length;
      copy = new Array(length);
    } else {
      const prototype = Object.getPrototypeOf(value);
      if (prototype !== null && prototype !== nativeObject.prototype) {
        // Boxed primitives carry only their internal value. Do not read
        // expandos or a shadowed valueOf, even on a String subclass.
        for (const {Type,unbox} of boxes) {
          if (!(value instanceof Type)) continue;
          let primitive:unknown;
          try { primitive = Reflect.apply(unbox,value,[]); }
          catch { return unsupported(); }
          const box:object = nativeObject(visit(primitive,depth));
          seen.set(value,box);
          return box;
        }
        unsupported();
      }
      copy = {};
    }
    seen.set(value,copy);
    for (const key of Object.keys(value)) {
      if (!Object.prototype.hasOwnProperty.call(value,key)) continue;
      if (key.length > left) unsupported();
      if (arrayLength !== undefined) {
        // A proxy can report an earlier length while enumerating a higher
        // index. Defining it would silently grow the accounted array. Keys
        // such as "01", "-0" and "4294967295" are ordinary properties.
        const index=Number(key);
        if (Number.isInteger(index) && index>=arrayLength && index<0xffff_ffff &&
            String(index)===key) unsupported();
      }
      charge(startup ? JSON.stringify(key).length + 4 : key.length);
      const child = visit(Reflect.get(value,key), depth + 1);
      Object.defineProperty(copy,key,{value:child,enumerable:true,configurable:true,writable:true});
    }
    return copy;
  }
  if (!startup) return visit(input,0);
  // Snapshot the environment first, with no leases or shared memory. The
  // same seen table then preserves object keys and aliases in workerData
  // without walking getters twice or giving the environment a second budget.
  copyingEnvironment=true;
  const environment=visit(startup.environment,0);
  copyingEnvironment=false;
  const value=visit(input,0);
  // Enable Error records only after the environment and workerData have
  // been fully snapshotted. Queued port messages share the same seen table,
  // depth, metadata and backing-store budgets with both earlier stages.
  if (startup.portQueues) records = [];
  const portQueues=startup.portQueues && visit(startup.portQueues,0);
  if (records?.length) {
    charge(8 + JSON.stringify("queueErrors").length + 4);
    startup.queueErrors = records;
  }
  startup.metadata=65_536-left;
  return portQueues ? {value,environment,portQueues} : {value,environment};
}
