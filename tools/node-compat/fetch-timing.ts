// Spec: docs/specs/node-compat.md
// Only node-fetch's private HTTP imports use this adapter. No Promise handlers,
// body listeners, signal subscriptions or additional network work are needed.
import {enqueueMicrotask as defer} from "./async-context.cjs";
import type {Performance} from "./performance.ts";

type TimingInfo = Parameters<Performance["markResourceTiming"]>[0];
type Trace = {info: Omit<TimingInfo, "endTime">; name?: string; current?: Exchange};
type Transport = {request: Function; STATUS_CODES?: object};
const {parseURL, serializeURL} = require("whatwg-url");
const apply = Reflect.apply;
const descriptor = Object.getOwnPropertyDescriptor;
const lower = String.prototype.toLowerCase;
let now: Performance["now"];
let mark: Performance["markResourceTiming"];
let current: Trace | undefined;
let dispatch: {trace: Trace; options: object} | undefined;

function stamp() {
  try { return now(); }
  catch { return undefined; }
}

// node-fetch 2 starts each redirect synchronously inside its response
// listener. A nested *public* fetch enters a fresh scope instead.
function within<T>(trace: Trace | undefined, call: () => T): T {
  const previous = current;
  current = trace;
  try { return call(); }
  finally { current = previous; }
}

export function observe(fetch: Function & {default: Function}, performance: Performance) {
  now = performance.now.bind(performance);
  mark = performance.markResourceTiming.bind(performance);
  const measured = new Proxy(fetch, {
    apply(target, receiver, args) {
      const startTime = stamp();
      const call = () => apply(target, receiver, args);
      if (startTime === undefined) return within(undefined, call);
      // Optional URL, size and phase fields must never come from application
      // properties on Object.prototype or invoke setters during HTTP dispatch.
      const info = {__proto__: null, startTime};
      const trace = {__proto__: null, info};
      return within(trace, call);
    },
  });
  fetch.default = measured;
  return measured;
}

export function transport(source: Transport) {
  const original = source.request;
  return {
    STATUS_CODES: source.STATUS_CODES,
    get request() {
      const send = source.request;
      const trace = current;
      if (!trace || send !== original) return send;
      return function(this: unknown, options: object) {
        const prior = dispatch;
        dispatch = {trace, options};
        try { return apply(send, this, arguments); }
        finally { dispatch = prior; }
      };
    },
  };
}

// Match the parser's options copy by identity. Neither user getters nor a
// second coercion of the fetch input are required to get the original URL.
export function normalized(input: unknown, options: object) {
  if (dispatch && dispatch.options === input) dispatch.options = options;
}

export function take(options: {href?: unknown}) {
  if (!dispatch || dispatch.options !== options) return;
  const {trace} = dispatch;
  dispatch = undefined;
  try {
    if (!trace.name) {
      const href = descriptor(options, "href")?.value;
      if (typeof href !== "string") return;
      const url = parseURL(href);
      if (!url || (url.scheme !== "http" && url.scheme !== "https")) return;
      url.username = url.password = "";
      trace.name = serializeURL(url, true); // exclude fragments
      trace.info.postRedirectStartTime = trace.info.startTime;
    } else {
      const next = stamp();
      if (next === undefined) return;
      trace.info.redirectStartTime ??= trace.info.startTime;
      // node-fetch follows at headers and discards the previous body.
      // Record the last transport data observed before it handled Location.
      const end = trace.current?.headersEnd;
      if (end !== undefined) trace.info.redirectEndTime = end;
      else delete trace.info.redirectEndTime;
      trace.info.postRedirectStartTime = next;
      delete trace.info.finalNetworkRequestStartTime;
      delete trace.info.firstInterimNetworkResponseStartTime;
      delete trace.info.finalNetworkResponseStartTime;
    }
    return trace.current = new Exchange(trace);
  } catch { return undefined; }
}

class Exchange {
  readonly #trace: Trace;
  #status: number | undefined;
  #arrival: number | undefined;
  #firstByte: number | null | undefined;
  #contentType = "";
  #encoding = "";
  constructor(trace: Trace) { this.#trace = trace; }

  sent() {
    const time = stamp();
    if (time !== undefined) this.#trace.info.finalNetworkRequestStartTime = time;
  }

  receiveHeaders() {
    this.#arrival = stamp();
    if (this.#firstByte === undefined) this.#firstByte = this.#arrival ?? null;
  }

  get headersEnd() { return this.#arrival; }

  interim(hasNextBytes: boolean) {
    if (this.#firstByte != null) {
      this.#trace.info.firstInterimNetworkResponseStartTime ??= this.#firstByte;
    }
    // A single read can finish one 1xx and start another response. Its
    // arrival time precedes all user continue/information callbacks.
    this.#firstByte = hasNextBytes ? this.#arrival ?? null : undefined;
  }

  header(key: string, value: string) {
    if (key === "content-type" && !this.#contentType) this.#contentType = value;
    if (key === "content-encoding") {
      this.#encoding = this.#encoding ? this.#encoding + ", " + value : value;
    }
  }

  headersReceived(status: number) {
    this.#status = status;
    if (this.#firstByte != null) this.#trace.info.finalNetworkResponseStartTime = this.#firstByte;
  }

  response(emit: () => boolean) {
    return within(this.#trace, emit);
  }

  finish(bytes?: number) {
    const trace = this.#trace;
    if (trace.current !== this) return; // superseded redirect or already reported
    delete trace.current;
    const name = trace.name;
    const status = this.#status;
    if (!name || status === undefined) return;
    const endTime = stamp();
    if (endTime === undefined) return;
    const info = {__proto__: null, ...trace.info, endTime};
    if (bytes !== undefined) {
      info.encodedBodySize = bytes;
      if (!this.#encoding || apply(lower, this.#encoding, []) === "identity") info.decodedBodySize = bytes;
    }
    const body = {contentType: this.#contentType, contentEncoding: this.#encoding};
    // Keep observer hooks out of the parser. Capture completion now, without
    // waiting for an application to drain the response or keeping a timer.
    try {
      defer(() => {
        try { mark(info, name, "fetch", globalThis, "", body, status); }
        catch { /* A full observer queue must not fail the request. */ }
      });
    } catch { /* The runtime may already be shutting down. */ }
  }
}
