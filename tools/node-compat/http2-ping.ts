// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";

export type PingCallback = (error:Error|null, duration?:number, payload?:Buffer) => void;
export type PingEvent = {ping:number[]} | {pong:number[]|null};
type Owner = {connecting:boolean; closed:boolean; destroyed:boolean; emit(event:string, value:Buffer):boolean};

function canceled() {
  return Object.assign(new Error("HTTP/2 ping canceled"), {code:"ERR_HTTP2_PING_CANCEL"});
}

// h2 supports a single user ping in flight. Serialize the Node queue, and
// measure each round trip from submission rather than from admission.
export class SessionPings {
  #queued: PingCallback[] = [];
  #active: PingCallback | undefined;
  #start = 0;

  constructor(private readonly owner:Owner, private readonly send:()=>void,
    private readonly maxOutstandingPings:number = 10) {}

  ping(payload:ArrayBufferView|PingCallback|undefined, callback?:PingCallback): boolean|undefined {
    if (this.owner.destroyed) throw Object.assign(new Error("The session has been destroyed"),
      {code:"ERR_HTTP2_INVALID_SESSION"});
    if (typeof payload === "function") {
      callback = payload;
      payload = undefined;
    }
    if (payload != null) {
      if (!ArrayBuffer.isView(payload)) throw Object.assign(new TypeError("Expected a payload buffer"),
        {code:"ERR_INVALID_ARG_TYPE"});
      if (payload.byteLength !== 8) throw Object.assign(new RangeError("HTTP/2 ping payload must be 8 bytes"),
        {code:"ERR_HTTP2_PING_LENGTH"});
    }
    if (typeof callback !== "function") throw Object.assign(new TypeError("Expected a callback"),
      {code:"ERR_INVALID_ARG_TYPE"});
    if (this.owner.connecting || this.owner.closed) {
      process.nextTick(callback, canceled());
      return;
    }
    if (payload != null) {
      throw Object.assign(new Error("The HTTP/2 codec selects the ping payload"), {code:"ENOTSUP"});
    }
    if (this.#queued.length + Number(!!this.#active) >= this.maxOutstandingPings) {
      process.nextTick(callback, canceled());
      return false;
    }
    this.#queued.push(callback);
    return this.#submit();
  }

  #submit(): boolean {
    if (this.#active || !this.#queued.length) return true;
    this.#active = this.#queued.shift();
    this.#start = performance.now();
    try {
      this.send();
      return true;
    } catch {
      this.cancel();
      return false;
    }
  }

  receive(update:PingEvent): void {
    if ("ping" in update) {
      if (this.owner.destroyed) return;
      this.owner.emit("ping", Buffer.from(update.ping));
      return;
    }
    const callback = this.#active;
    if (!callback) return;
    this.#active = undefined;
    try {
      if (update.pong) callback(null, performance.now() - this.#start, Buffer.from(update.pong));
      else callback(canceled());
    } finally {
      if (this.owner.closed || this.owner.destroyed) this.cancel();
      else this.#submit();
    }
  }

  cancel(): void {
    if (this.#active) this.#queued.unshift(this.#active);
    this.#active = undefined;
    for (const callback of this.#queued.splice(0)) process.nextTick(callback, canceled());
  }
}
