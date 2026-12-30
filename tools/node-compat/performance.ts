// Spec: docs/specs/node-compat.md
import {EventTarget} from "event-target-shim";
import {inspect} from "node:util";
import {received} from "./argument-errors.ts";

declare const __CAVETTO_WEB__: boolean;
declare const __CAVETTO_CHILD__: boolean;
// Only main realms provide tracing. A child has the local timeline and
// its existing scheduler clock, with no native app or async_hooks bridge.
const trace: typeof import("./trace-events.ts") | undefined = __CAVETTO_CHILD__ ? undefined : require("./trace-events.ts");
const native: typeof import("./bridge.cjs") | undefined = __CAVETTO_WEB__ || __CAVETTO_CHILD__ ? undefined : require("./bridge.cjs");
const histograms: typeof import("./histogram.ts") = require("./histogram.ts");
export const createHistogram = histograms.createHistogram;
export const importHistogram = __CAVETTO_WEB__ || __CAVETTO_CHILD__ ? undefined : histograms.importHistogram;
export const createSlidingWindowHistogram = histograms.createSlidingWindowHistogram;
export const monitorEventLoopDelay = __CAVETTO_WEB__ || __CAVETTO_CHILD__ ? undefined : histograms.monitorEventLoopDelay;
export const constants = Object.freeze(require("./linux-constants.json").performance as Record<string,number>);

type Kind = "mark" | "measure" | "function" | "resource";
const createEntry = Symbol("createEntry");
function illegal(): never {
  throw Object.assign(new TypeError("Illegal constructor"), {code:"ERR_ILLEGAL_CONSTRUCTOR"});
}

type MarkOptions = {detail?: unknown; startTime?: number};
type MeasureOptions = {start?: number | string; end?: number | string; duration?: number; detail?: unknown};

// WASI and native realms each provide a monotonic clock. Only the absolute
// time origin consults the wall clock, once before application evaluation.
const now: () => number = __CAVETTO_CHILD__ ? require("./thread-timers.ts").workerElapsed
  : __CAVETTO_WEB__ ? require("./web-timers.ts").webElapsed
  : () => native!.rpc("now");
// Node queues observer delivery and resource-buffer overflow as immediates
// after the current microtask checkpoint. Retain the real provider.
const schedule = globalThis.setImmediate;

function duration(value: number) {
  if (typeof value !== "number") {
    throw Object.assign(new TypeError('The "startTime" argument must be of type number. Received ' + received(value)),
      {code:"ERR_INVALID_ARG_TYPE"});
  }
  if (value < 0) {
    throw Object.assign(new TypeError(`${value} is not a valid timestamp`),
      {code:"ERR_PERFORMANCE_INVALID_TIMESTAMP"});
  }
  return value;
}

const markTimes = new Map<string,number>();
const reservedMarks = new Set<string>([
  "nodeStart","v8Start","environment","loopStart","loopExit","bootstrapComplete",
]);
function writableMarkName(name: string): string {
  const key = `${name}`;
  if (reservedMarks.has(key)) {
    throw Object.assign(new TypeError("The argument 'name' is invalid. Received " + inspect(key)),
      {code:"ERR_INVALID_ARG_VALUE"});
  }
  return key;
}

type EntryData = {name:string; entryType:Kind; startTime:number; duration:number; detail:unknown; bufferedType:"mark" | "measure" | "resource" | undefined};
const entryData = new WeakMap<PerformanceEntry,EntryData>();
function entryValues(entry:PerformanceEntry) {
  const data = entryData.get(entry);
  if (!data) throw Object.assign(new TypeError("Expected a PerformanceEntry"),{code:"ERR_INVALID_THIS"});
  return data;
}

export class PerformanceEntry {
  constructor(token: symbol, type: Kind, name: string, start: number, length: number, detail: unknown) {
    if (token !== createEntry) illegal();
    entryData.set(this,{name:String(name),entryType:type,startTime:start,duration:length,detail,
      bufferedType:type === "resource" ? "resource" : undefined});
  }
  get name() { return entryValues(this).name; }
  get entryType() { return entryValues(this).entryType; }
  get startTime() { return entryValues(this).startTime; }
  get duration() { return entryValues(this).duration; }
  toJSON(): Record<string,unknown> {
    const {name,entryType,startTime,duration} = entryValues(this);
    return {name,entryType,startTime,duration};
  }
}

export class PerformanceMark extends PerformanceEntry {
  constructor(name: string, options: MarkOptions | undefined = undefined) {
    if (arguments.length === 0) {
      throw Object.assign(new TypeError('The "name" argument must be specified'),
        {code:"ERR_MISSING_ARGS"});
    }
    const key = writableMarkName(name);
    if (options != null && (typeof options !== "object" || Array.isArray(options))) {
      throw Object.assign(new TypeError('The "options" argument must be of type object. Received ' + received(options)),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    const timestamp = duration(options?.startTime ?? now());
    markTimes.set(key,timestamp);
    const detail = options?.detail;
    super(createEntry,"mark",key,timestamp,0,detail != null ? structuredClone(detail) : null);
  }
  get detail() { return entryValues(this).detail; }
  override toJSON() { return {...super.toJSON(),detail:entryValues(this).detail}; }
}

export class PerformanceMeasure extends PerformanceEntry {
  constructor(token: symbol, name: string, start: number, end: number, detail: unknown) {
    super(token,"measure",name,start,end-start,detail != null ? structuredClone(detail) : null);
  }
  get detail() { return entryValues(this).detail; }
  override toJSON() { return {...super.toJSON(),detail:entryValues(this).detail}; }
}

for (const key of ["name","entryType","startTime","duration","toJSON"]) {
  Object.defineProperty(PerformanceEntry.prototype,key,{enumerable:true});
}
for (const type of [PerformanceMark,PerformanceMeasure]) {
  Object.defineProperty(type.prototype,"detail",{enumerable:true});
}

type TimingInfo = {
  startTime: number; endTime: number;
  finalServiceWorkerStartTime?: number; redirectStartTime?: number; redirectEndTime?: number;
  postRedirectStartTime?: number; finalNetworkRequestStartTime?: number;
  finalNetworkResponseStartTime?: number; firstInterimNetworkResponseStartTime?: number;
  // A transport can report wire completion without observing decoded bytes.
  encodedBodySize?: number; decodedBodySize?: number; renderBlocking?: boolean;
  finalConnectionTimingInfo?: {
    ALPNNegotiatedProtocol?: string; domainLookupStartTime?: number; domainLookupEndTime?: number;
    connectionStartTime?: number; connectionEndTime?: number; secureConnectionStartTime?: number;
  } | null;
};
type BodyInfo = {contentType?: string; contentEncoding?: string};
function resourceFields(info: TimingInfo, initiatorType: string, cacheMode: string,
                        body: BodyInfo | undefined, responseStatus: number | undefined, deliveryType: string) {
  const conn = info.finalConnectionTimingInfo;
  return {
    initiatorType, nextHopProtocol:conn?.ALPNNegotiatedProtocol,
    workerStart:info.finalServiceWorkerStartTime, redirectStart:info.redirectStartTime,
    redirectEnd:info.redirectEndTime, fetchStart:info.postRedirectStartTime,
    domainLookupStart:conn?.domainLookupStartTime, domainLookupEnd:conn?.domainLookupEndTime,
    connectStart:conn?.connectionStartTime, connectEnd:conn?.connectionEndTime,
    secureConnectionStart:conn?.secureConnectionStartTime, requestStart:info.finalNetworkRequestStartTime,
    finalResponseHeadersStart:info.finalNetworkResponseStartTime,
    firstInterimResponseStart:info.firstInterimNetworkResponseStartTime ?? 0,
    responseStart:info.firstInterimNetworkResponseStartTime || info.finalNetworkResponseStartTime,
    responseEnd:info.endTime,
    transferSize:cacheMode === "local" ? 0 : cacheMode === "validated" ? 300 :
      info.encodedBodySize === undefined ? undefined : info.encodedBodySize + 300,
    encodedBodySize:info.encodedBodySize, decodedBodySize:info.decodedBodySize,
    deliveryType, responseStatus, renderBlockingStatus:info.renderBlocking ? "blocking" : "non-blocking",
    contentType:body?.contentType ?? "", contentEncoding:body?.contentEncoding ?? "",
  };
}
type ResourceFields = ReturnType<typeof resourceFields>;
const resources = new WeakMap<PerformanceResourceTiming, ResourceFields>();
function resourceData(entry: PerformanceResourceTiming) {
  const data = resources.get(entry);
  if (!data) throw Object.assign(new TypeError("Expected a PerformanceResourceTiming"),{code:"ERR_INVALID_THIS"});
  return data;
}
export interface PerformanceResourceTiming extends Readonly<ResourceFields> {}
export class PerformanceResourceTiming extends PerformanceEntry {
  constructor(token: symbol, name:string, info: TimingInfo, fields: ResourceFields) {
    if (token !== createEntry) illegal();
    super(token,"resource",name,info.startTime,info.endTime-info.startTime,undefined);
    resources.set(this,fields);
  }
  override toJSON() {
    const {name,entryType,startTime,duration} = this;
    return {name,entryType,startTime,duration,...resourceData(this)};
  }
  [Symbol.for("nodejs.util.inspect.custom")]() {
    const rows = Object.entries(this.toJSON()).map(([key,value])=>key+": "+inspect(value));
    return "PerformanceResourceTiming {\n  " + rows.join(",\n  ") + "\n}";
  }
}
Object.defineProperty(PerformanceResourceTiming.prototype, Symbol.toStringTag,
  {value:"PerformanceResourceTiming",configurable:true});
const fieldNames = Object.keys(resourceFields({startTime:0,endTime:0,encodedBodySize:0,decodedBodySize:0},
  "","",undefined,undefined,"")) as (keyof ResourceFields)[];
for (const name of fieldNames) {
  Object.defineProperty(PerformanceResourceTiming.prototype,name,{
    enumerable:true,configurable:true,get(this: PerformanceResourceTiming){ return resourceData(this)[name]; },
  });
}

const createEntryList = Symbol("createEntryList");
export class PerformanceObserverEntryList {
  readonly #entries: PerformanceEntry[];
  constructor(token: symbol | undefined = undefined, entries: PerformanceEntry[] = []) {
    if (token !== createEntryList) illegal();
    // Observer batches are stable snapshots. The live timeline must
    // remain in insertion order as new marks arrive and old ones clear.
    this.#entries = entries === timeline ? entries : entries.sort((a, b) => a.startTime - b.startTime);
  }
  static #validate(list: PerformanceObserverEntryList) {
    if (list === null || (typeof list !== "object" && typeof list !== "function") || !(#entries in list)) {
      throw Object.assign(new TypeError("Expected a PerformanceObserverEntryList"), {code:"ERR_INVALID_THIS"});
    }
  }
  #sorted() {
    const entries = this.#entries.slice();
    return this.#entries === timeline ? entries.sort((a, b) => a.startTime - b.startTime) : entries;
  }
  getEntries() {
    PerformanceObserverEntryList.#validate(this);
    return this.#sorted();
  }
  getEntriesByType(type: string) {
    PerformanceObserverEntryList.#validate(this);
    if (arguments.length === 0) {
      throw Object.assign(new TypeError('The "type" argument must be specified'), {code:"ERR_MISSING_ARGS"});
    }
    type = `${type}`;
    return this.#sorted().filter(entry => entry.entryType === type);
  }
  getEntriesByName(name: string, type: string | undefined = undefined) {
    PerformanceObserverEntryList.#validate(this);
    if (arguments.length === 0) {
      throw Object.assign(new TypeError('The "name" argument must be specified'), {code:"ERR_MISSING_ARGS"});
    }
    name = `${name}`;
    return this.#sorted().filter(entry => entry.name === name && (type == null || type === entry.entryType));
  }
}
Object.defineProperties(PerformanceObserverEntryList.prototype, {
  getEntries:{enumerable:true},
  getEntriesByType:{enumerable:true},
  getEntriesByName:{enumerable:true},
  [Symbol.toStringTag]:{value:"PerformanceObserverEntryList",configurable:true},
});

const timeline: PerformanceEntry[] = [];
const observers = new Set<PerformanceObserver>();
const pendingObservers = new Set<PerformanceObserver>();
const publish = Symbol("publish");
type ObserverCallback = (list: PerformanceObserverEntryList, observer: PerformanceObserver) => void;

const supportedEntryTypes = Object.freeze(["mark", "measure", "function", "resource"]);
export class PerformanceObserver {
  static get supportedEntryTypes() { return supportedEntryTypes; }
  readonly #callback: ObserverCallback;
  readonly #types = new Set<string>();
  readonly #pending: PerformanceEntry[] = [];
  #mode: "single" | "multiple" | undefined;
  static #scheduled = false;

  constructor(callback: ObserverCallback) {
    if (typeof callback !== "function") {
      throw Object.assign(new TypeError("Expected observer callback"), {code: "ERR_INVALID_ARG_TYPE"});
    }
    this.#callback = callback;
  }

  observe(options: {entryTypes?: string[]; type?: string; buffered?: boolean} = {}) {
    if (!options || typeof options !== "object" || Array.isArray(options)) {
      throw Object.assign(new TypeError('The "options" argument must be of type object. Received ' + received(options)),
        {code: "ERR_INVALID_ARG_TYPE"});
    }
    const {type, entryTypes, buffered} = {...options};
    if (type === undefined && entryTypes === undefined) {
      throw Object.assign(new TypeError('The "options.entryTypes" and "options.type" arguments must be specified'),
        {code: "ERR_MISSING_ARGS"});
    }
    if (type != null && entryTypes != null) {
      const message = "The property 'options.entryTypes' options.entryTypes can not set with options.type together. Received ";
      throw Object.assign(new TypeError(message + inspect(entryTypes)), {code: "ERR_INVALID_ARG_VALUE"});
    }
    if (this.#mode === "single" && entryTypes !== undefined) {
      throw new DOMException("PerformanceObserver can not change to multiple observations", "InvalidModificationError");
    }
    if (this.#mode === "multiple" && type !== undefined) {
      throw new DOMException("PerformanceObserver can not change to single observation", "InvalidModificationError");
    }
    if (type === undefined) {
      this.#mode = "multiple";
      if (!Array.isArray(entryTypes)) {
        throw Object.assign(new TypeError('The "options.entryTypes" property must be string[]. Received ' + received(entryTypes)),
          {code: "ERR_INVALID_ARG_TYPE"});
      }
      this.#types.clear();
      for (let index = 0; index < entryTypes.length; index++) {
        const kind = entryTypes[index];
        if (kind && supportedEntryTypes.includes(kind)) this.#types.add(kind);
      }
      if (!this.#types.size) return this.disconnect();
    } else {
      this.#mode = "single";
      if (!supportedEntryTypes.includes(type)) return;
      this.#types.add(type);
      if (buffered) {
        const entries = timeline.filter(entry => entryValues(entry).bufferedType === type);
        entries.sort((a, b) => a.startTime - b.startTime);
        for (const entry of entries) this.#pending.push(entry);
        this.#schedule();
      }
    }
    observers.add(this);
  }

  [publish](entry: PerformanceEntry) {
    if (!this.#types.has(entry.entryType)) return;
    this.#pending.push(entry);
    this.#schedule();
  }

  #schedule() {
    pendingObservers.add(this);
    if (PerformanceObserver.#scheduled) return;
    PerformanceObserver.#scheduled = true;
    try {
      schedule(() => {
        PerformanceObserver.#scheduled = false;
        const batch = [...pendingObservers];
        pendingObservers.clear();
        for (const observer of batch) {
          observer.#callback(new PerformanceObserverEntryList(createEntryList, observer.takeRecords()), observer);
        }
      });
    } catch (error) {
      // Admission can fail at the realm's timer limit. Leave records available
      // to takeRecords(), and allow a later publish to request another turn.
      PerformanceObserver.#scheduled = false;
      pendingObservers.clear();
      throw error;
    }
  }
  takeRecords() { return this.#pending.splice(0); }
  disconnect() {
    observers.delete(this);
    pendingObservers.delete(this);
    this.#mode = undefined;
    this.#types.clear();
    this.#pending.length = 0;
  }
}

function record<T extends PerformanceEntry>(entry: T): T {
  const type = entry.entryType;
  const data = entryValues(entry);
  if ((data.entryType === "mark" || data.entryType === "measure") &&
      (type === "mark" || type === "measure")) {
    data.bufferedType = type;
    timeline.push(entry);
  }
  trace?.recordPerformance(entry);
  for (const observer of observers) observer[publish](entry);
  return entry;
}
function clear(type: string, name?: string) {
  let count = 0;
  for (const entry of timeline) {
    if (entryValues(entry).bufferedType !== type || (name !== undefined && name !== entry.name)) timeline[count++] = entry;
  }
  timeline.length = count;
}

function resolveMark(mark: string | number): number {
  if (typeof mark === "number") return duration(mark);
  const key = `${mark}`;
  if (native && reservedMarks.has(key)) {
    switch (key) {
      case "nodeStart":
      case "environment":
      case "loopStart":
      case "loopExit":
      case "bootstrapComplete":
        return performance.nodeTiming[key];
    }
  }
  const timestamp = markTimes.get(key);
  if (timestamp !== undefined) return timestamp;
  throw new DOMException(`The "${key}" performance mark has not been set`,"SyntaxError");
}

class FunctionEntry extends PerformanceEntry {
  get detail() { return entryValues(this).detail; }
  override toJSON() { return {...super.toJSON(),detail:this.detail}; }
}

export function timerify<T extends unknown[], R>(fn: (...args: T) => R, options: {histogram?:unknown}={}) {
  if (typeof fn !== "function") {
    throw Object.assign(new TypeError('The "fn" argument must be of type function'),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if (!options || typeof options !== "object" || Array.isArray(options)) {
    throw Object.assign(new TypeError('The "options" argument must be of type object'),{code:"ERR_INVALID_ARG_TYPE"});
  }
  const {histogram} = options;
  if (histogram !== undefined && (!histograms.isRecordable(histogram) || typeof histogram.record !== "function")) {
    throw Object.assign(new TypeError('The "options.histogram" property must be an instance of RecordableHistogram'),{code:"ERR_INVALID_ARG_TYPE"});
  }
  const wrapped = function(this: unknown, ...args: T) {
    const start = now();
    const result: R = new.target ? Reflect.construct(fn,args) : Reflect.apply(fn,this,args);
    const name = fn.name;
    const finish = () => {
      const elapsed = now()-start;
      if (histogram) histogram.record(Math.max(1,Math.ceil(elapsed*1e6)));
      const entry = new FunctionEntry(createEntry,"function",name,start,elapsed,args);
      record(Object.assign(entry,args));
    };
    const pending = result as {finally?: (callback:()=>void)=>unknown} | null;
    if (!new.target && typeof pending?.finally === "function") return pending.finally(finish);
    finish();
    return result;
  };
  return Object.defineProperties(wrapped,{
    name:{value:"timerified " + fn.name,configurable:false,enumerable:true},
    length:{value:fn.length,configurable:false,enumerable:true},
  });
}

type Utilization = {idle: number; active: number};
type LoopTiming = Utilization & {loopStart:number; bootstrapComplete:number};
function loopTiming(): LoopTiming {
  if (!native) throw Object.assign(new Error("No native event loop"), {code: "ENOTSUP"});
  return native.rpc("loop_timing");
}

export function eventLoopUtilization(first?: Utilization, second?: Utilization) {
  const end = first && second ? first : loopTiming();
  const start = second ?? first;
  const active = end.active - (start?.active ?? 0);
  const idle = end.idle - (start?.idle ?? 0);
  const total = idle + active;
  return {idle,active,utilization:total ? active/total : 0};
}
class NodeTiming {
  readonly name = "node";
  readonly entryType = "node";
  readonly startTime = 0;
  readonly nodeStart = 0;
  readonly environment = now();
  readonly loopExit = -1;
  get duration() { return now(); }
  get loopStart() { return loopTiming().loopStart; }
  get idleTime() { return loopTiming().idle; }
  get bootstrapComplete() { return loopTiming().bootstrapComplete; }
  toJSON() {
    const {loopStart,idle,bootstrapComplete} = loopTiming();
    return {...this,duration:this.duration,loopStart,idleTime:idle,bootstrapComplete};
  }
}

const timeOrigin = Date.now() - now();
const performanceInstances = new WeakSet<Performance>();
function validatePerformance(receiver: Performance) {
  if (!performanceInstances.has(receiver)) {
    throw Object.assign(new TypeError('Value of "this" must be of type Performance'),
      {code:"ERR_INVALID_THIS"});
  }
}
export class Performance extends EventTarget("resourcetimingbufferfull") {
  declare readonly nodeTiming: NodeTiming;
  declare readonly eventLoopUtilization: typeof eventLoopUtilization;
  declare readonly timerify: typeof timerify;
  constructor(token: symbol) {
    if (token !== createEntry) illegal();
    super();
    performanceInstances.add(this);
  }
  readonly #list = new PerformanceObserverEntryList(createEntryList, timeline);
  #capacity = 250;
  #resourceCount = 0;
  #waiting: PerformanceResourceTiming[] = [];
  #pending = false;
  getEntries() { validatePerformance(this); return this.#list.getEntries(); }
  getEntriesByType(type: string) {
    validatePerformance(this);
    if (!arguments.length) throw Object.assign(new TypeError('The "type" argument must be specified'), {code:"ERR_MISSING_ARGS"});
    return this.#list.getEntriesByType(type);
  }
  getEntriesByName(name: string, type: string | undefined = undefined) {
    validatePerformance(this);
    if (!arguments.length) throw Object.assign(new TypeError('The "name" argument must be specified'), {code:"ERR_MISSING_ARGS"});
    return this.#list.getEntriesByName(name,type);
  }
  setResourceTimingBufferSize(maxSize: number) {
    validatePerformance(this);
    if (!arguments.length) throw Object.assign(new TypeError('The "maxSize" argument must be specified'),
      {code:"ERR_MISSING_ARGS"});
    if (typeof maxSize === "bigint" || typeof maxSize === "symbol") {
      const type = typeof maxSize === "bigint" ? "BigInt" : "Symbol";
      throw Object.assign(new TypeError("maxSize is a "+type+" and cannot be converted to a number."),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    this.#capacity = Number(maxSize) >>> 0;
  }
  clearResourceTimings(name?: string) {
    validatePerformance(this);
    const before = timeline.length;
    clear("resource",name);
    this.#resourceCount -= before - timeline.length;
  }
  markResourceTiming(info: TimingInfo, url: string, initiatorType:string, _global:unknown, cacheMode:string,
                     body?:BodyInfo, status?:number, deliveryType="") {
    if (cacheMode !== "" && cacheMode !== "local") {
      throw Object.assign(new TypeError("Invalid cache mode"),{code:"ERR_INVALID_ARG_VALUE"});
    }
    const entry = new PerformanceResourceTiming(createEntry,url,info,
      resourceFields(info,initiatorType,cacheMode,body,status,deliveryType));
    for (const observer of observers) observer[publish](entry);
    if (!this.#pending && this.#resourceCount < this.#capacity) {
      timeline.push(entry);
      this.#resourceCount++;
    } else {
      this.#waiting.push(entry);
      if (!this.#pending) {
        this.#pending = true;
        try {
          schedule(() => this.#flushResources());
        } catch (error) {
          this.#waiting.length = 0;
          this.#pending = false;
          throw error;
        }
      }
    }
    return entry;
  }
  #flushResources() {
    // Listeners can make room by clearing entries or raising the limit.
    // Observers already received every entry, including discarded ones.
    try {
      let next = 0;
      while (next < this.#waiting.length) {
        const remaining = this.#waiting.length - next;
        this.dispatchEvent({type:"resourcetimingbufferfull"});
        while (next < this.#waiting.length && this.#resourceCount < this.#capacity) {
          timeline.push(this.#waiting[next++]!);
          this.#resourceCount++;
        }
        if (this.#waiting.length - next >= remaining) break;
      }
    } finally {
      this.#waiting.length = 0;
      this.#pending = false;
    }
  }
  get timeOrigin() { validatePerformance(this); return timeOrigin; }

  now() { validatePerformance(this); return now(); }
  mark(name: string, options?: MarkOptions) {
    validatePerformance(this);
    return record(new PerformanceMark(name, options));
  }
  clearMarks(name?: string) {
    validatePerformance(this);
    const key = name === undefined ? undefined : writableMarkName(name);
    if (key === undefined) markTimes.clear();
    else markTimes.delete(key);
    clear("mark",key);
  }
  clearMeasures(name?: string) { validatePerformance(this); clear("measure", name); }
  measure(name: string, start?: string | MeasureOptions, end?: string) {
    validatePerformance(this);
    if (typeof name !== "string") {
      throw Object.assign(new TypeError('The "name" argument must be of type string. Received ' + received(name)),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    const options = typeof start === "object" && start !== null ? start : undefined;
    const from = options?.start;
    const to = options?.end;
    const length = options?.duration;
    const timed = from !== undefined || to !== undefined;
    if (timed && (end !== undefined || (from !== undefined && to !== undefined && length !== undefined))) {
      throw Object.assign(new TypeError("Invalid start, end and duration"),
        {code:"ERR_PERFORMANCE_MEASURE_INVALID_OPTIONS"});
    }
    const endpoint = end !== undefined ? end : to;
    const finish = endpoint !== undefined ? resolveMark(endpoint)
      : from !== undefined && length !== undefined ? resolveMark(from) + resolveMark(length)
      : now();
    const origin = typeof start === "string" ? start : from;
    const begin = origin !== undefined ? resolveMark(origin)
      : timed && length !== undefined ? finish - resolveMark(length)
      : 0;
    const detail = (start as MeasureOptions | undefined)?.detail;
    return record(new PerformanceMeasure(createEntry,name,begin,finish,detail));
  }
  toJSON() {
    validatePerformance(this);
    const {timeOrigin} = this;
    if (!native) return {timeOrigin};
    return {timeOrigin, nodeTiming: this.nodeTiming.toJSON(), eventLoopUtilization: eventLoopUtilization()};
  }
}

Object.defineProperties(Performance.prototype,{
  timeOrigin:{enumerable:true},
  timerify:{value:timerify,configurable:true,writable:true},
});
if (native) {
  Object.defineProperties(Performance.prototype, {
    nodeTiming: {value: new NodeTiming(), configurable: true, writable: true},
    eventLoopUtilization: {value: eventLoopUtilization, configurable: true, writable: true},
  });
}
export const performance = new Performance(createEntry);
