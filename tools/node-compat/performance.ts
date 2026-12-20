// Spec: docs/specs/node-compat.md
import {rpc} from "./bridge.cjs";
import {recordPerformance} from "./trace-events.ts";

type Kind = "mark" | "measure" | "function";
type MarkOptions = {detail?: unknown; startTime?: number};
type MeasureOptions = {start?: number | string; end?: number | string; duration?: number; detail?: unknown};

function now(): number { return rpc("now"); }
function duration(value: number) {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) {
    throw Object.assign(new RangeError("Invalid performance timestamp"), {code: "ERR_OUT_OF_RANGE"});
  }
  return value;
}

export class PerformanceEntry {
  readonly name: string;
  readonly entryType: Kind;
  readonly startTime: number;
  readonly duration: number;
  readonly detail: unknown;
  constructor(type: Kind, name: string, start: number, length: number, detail: unknown) {
    this.name = String(name);
    this.entryType = type;
    this.startTime = start;
    this.duration = length;
    this.detail = detail;
  }
  toJSON() {
    const {name, entryType, startTime, duration, detail} = this;
    return {name, entryType, startTime, duration, detail};
  }
}

export class PerformanceMark extends PerformanceEntry {
  constructor(name: string, options: MarkOptions = {}) {
    super("mark", name, duration(options.startTime ?? now()), 0, structuredClone(options.detail ?? null));
  }
}

export class PerformanceMeasure extends PerformanceEntry {
  constructor(name: string, start: number, end: number, detail: unknown) {
    super("measure", name, start, end - start, structuredClone(detail ?? null));
  }
}

export class PerformanceObserverEntryList {
  readonly #entries: PerformanceEntry[];
  constructor(entries: PerformanceEntry[]) { this.#entries = entries; }
  getEntries() {
    return [...this.#entries].sort((a, b) => a.startTime - b.startTime);
  }
  getEntriesByType(type: string) {
    return this.getEntries().filter(entry => entry.entryType === type);
  }
  getEntriesByName(name: string, type?: string) {
    return this.getEntries().filter(entry => entry.name === name && (!type || type === entry.entryType));
  }
}

const timeline: PerformanceEntry[] = [];
const observers = new Set<PerformanceObserver>();
const publish = Symbol("publish");
type ObserverCallback = (list: PerformanceObserverEntryList, observer: PerformanceObserver) => void;

export class PerformanceObserver {
  static readonly supportedEntryTypes = Object.freeze(["mark", "measure", "function"]);
  readonly #callback: ObserverCallback;
  readonly #types = new Set<string>();
  #pending: PerformanceEntry[] = [];
  #scheduled = false;

  constructor(callback: ObserverCallback) {
    if (typeof callback !== "function") {
      throw Object.assign(new TypeError("Expected observer callback"), {code: "ERR_INVALID_ARG_TYPE"});
    }
    this.#callback = callback;
  }

  observe(options: {entryTypes?: string[]; type?: string; buffered?: boolean}) {
    if ((options.type === undefined) === (options.entryTypes === undefined)) {
      throw Object.assign(new TypeError("Specify either entryTypes or type"), {code: "ERR_INVALID_ARG_VALUE"});
    }
    if (options.entryTypes) this.#types.clear();
    for (const kind of options.entryTypes ?? [options.type]) {
      if (kind && PerformanceObserver.supportedEntryTypes.includes(kind)) this.#types.add(kind);
    }
    if (this.#types.size) observers.add(this);
    if (options.buffered && options.type) {
      for (const entry of timeline) if (entry.entryType === options.type) this[publish](entry);
    }
  }

  [publish](entry: PerformanceEntry) {
    if (!this.#types.has(entry.entryType)) return;
    this.#pending.push(entry);
    if (this.#scheduled) return;
    this.#scheduled = true;
    setImmediate(() => {
      this.#scheduled = false;
      if (this.#pending.length) this.#callback(new PerformanceObserverEntryList(this.takeRecords()), this);
    });
  }
  takeRecords() { return this.#pending.splice(0); }
  disconnect() {
    observers.delete(this);
    this.#types.clear();
    this.#pending.length = 0;
  }
}

function record<T extends PerformanceEntry>(entry: T): T {
  if (entry.entryType !== "function") timeline.push(entry);
  recordPerformance(entry);
  for (const observer of observers) observer[publish](entry);
  return entry;
}
function clear(type: string, name?: string) {
  let count = 0;
  for (const entry of timeline) {
    if (entry.entryType !== type || (name !== undefined && name !== entry.name)) timeline[count++] = entry;
  }
  timeline.length = count;
}

function resolveMark(mark: string | number) {
  if (typeof mark === "number") return duration(mark);
  for (let index = timeline.length - 1; index >= 0; index--) {
    const entry = timeline[index];
    if (entry?.entryType === "mark" && entry.name === mark) return entry.startTime;
  }
  throw Object.assign(new Error("Unknown performance mark: " + mark), {name: "SyntaxError"});
}

export function timerify<T extends unknown[], R>(fn: (...args: T) => R) {
  return function(this: unknown, ...args: T) {
    const start = now();
    const finish = () => record(new PerformanceEntry("function", fn.name, start, now() - start, args));
    const result = Reflect.apply(fn, this, args);
    if (result instanceof Promise) return result.finally(finish);
    finish();
    return result;
  };
}

export class Performance extends PerformanceObserverEntryList {
  readonly timeOrigin = Date.now() - now();
  constructor() { super(timeline); }
  now() { return now(); }
  mark(name: string, options?: MarkOptions) { return record(new PerformanceMark(name, options)); }
  clearMarks(name?: string) { clear("mark", name); }
  clearMeasures(name?: string) { clear("measure", name); }
  measure(name: string, start?: string | MeasureOptions, end?: string) {
    const options = typeof start === "object" ? start : {start, end, duration: undefined, detail: undefined};
    const hasStart = options.start !== undefined;
    const hasEnd = options.end !== undefined;
    const length = options.duration === undefined ? undefined : duration(options.duration);
    if ((typeof start === "object" && end !== undefined) || (length !== undefined && hasStart === hasEnd)) {
      throw Object.assign(new TypeError("Invalid start, end and duration"), {code: "ERR_INVALID_ARG_VALUE"});
    }
    const from = options.start === undefined ? undefined : resolveMark(options.start);
    const to = options.end === undefined ? undefined : resolveMark(options.end);
    const finish = to ?? (length === undefined ? now() : (from ?? 0) + length);
    const begin = from ?? (length === undefined ? 0 : finish - length);
    return record(new PerformanceMeasure(name, begin, finish, options.detail));
  }
  timerify = timerify;
  toJSON() { return {timeOrigin: this.timeOrigin}; }
}

export const performance = new Performance();
