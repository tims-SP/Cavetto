// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {SessionPings, type PingEvent} from "./http2-ping.ts";
import {received} from "./argument-errors.ts";

export const constants = Object.freeze(require("./linux-constants.json").http2 as typeof import("node:http2").constants);
export const sensitiveHeaders = Symbol("nodejs.http2.sensitiveHeaders");
const defaults = {
  headerTableSize: 4096, enablePush: true, initialWindowSize: 65535,
  maxFrameSize: 16384, maxConcurrentStreams: 0xffffffff, maxHeaderSize: 65535,
  maxHeaderListSize: 65535, enableConnectProtocol: false,
};
type Field = keyof typeof defaults;
export type Settings = Partial<typeof defaults> & {customSettings?: Record<string,number>};
const fields = new Map<number,Field>([
  [1,"headerTableSize"], [2,"enablePush"], [3,"maxConcurrentStreams"], [4,"initialWindowSize"],
  [5,"maxFrameSize"], [6,"maxHeaderListSize"], [8,"enableConnectProtocol"],
]);
export function getDefaultSettings(): typeof defaults {
  return Object.assign(Object.create(null),defaults);
}
function invalid(name: string,value: unknown,boolean = false) {
  const Kind = boolean ? TypeError : RangeError;
  return Object.assign(new Kind(`Invalid value for setting "${name}": ${String(value)}`),
    {code:"ERR_HTTP2_INVALID_SETTING_VALUE"});
}
function check(name: Field, value: unknown) {
  if (typeof defaults[name] === "boolean") {
    if (typeof value !== "boolean") throw invalid(name,value,true);
    return Number(value);
  }
  const min = name === "maxFrameSize" ? 16384 : 0;
  const max = name === "maxFrameSize" ? 0xffffff : name === "initialWindowSize" ? 0x7fffffff : 0xffffffff;
  if (typeof value !== "number" || !Number.isInteger(value) || value < min || value > max) throw invalid(name,value);
  return value;
}
export function getPackedSettings(settings: Settings = {}) {
  if (settings === null || typeof settings !== "object" || Array.isArray(settings)) {
    throw Object.assign(new TypeError('The "settings" argument must be of type object. Received '+received(settings)),
      {code:"ERR_INVALID_ARG_TYPE"});
  }
  const pairs: [number,number][] = [];
  for (const [id,key] of fields) {
    const value = settings[key];
    if (value !== undefined) check(key,value);
    if (id === 6 && settings.maxHeaderSize !== undefined) {
      pairs.push([id,check("maxHeaderSize",settings.maxHeaderSize)]);
    } else if (value !== undefined) pairs.push([id,Number(value)]);
  }
  const custom = Object.entries(settings.customSettings ?? {});
  if (custom.length > 10) {
    throw Object.assign(new RangeError("Too many custom settings"),{code:"ERR_HTTP2_TOO_MANY_CUSTOM_SETTINGS"});
  }
  for (const [key,value] of custom) {
    const id=Number(key);
    if (!Number.isInteger(id) || id<1 || id>65535 || !Number.isInteger(value) || value<0 || value>0xffffffff) {
      throw invalid(key,value);
    }
    if (!fields.has(id)) pairs.push([id,value]);
  }
  const buffer=Buffer.alloc(pairs.length*6);
  for (const [index,[id,value]] of pairs.entries()) {
    buffer.writeUInt16BE(id,index*6);
    buffer.writeUInt32BE(value,index*6+2);
  }
  return buffer;
}
export function getUnpackedSettings(input: ArrayBufferView, options: {validate?: boolean} | null = {}) {
  if (!ArrayBuffer.isView(input) || input instanceof DataView) {
    throw Object.assign(new TypeError('The "buf" argument must be an instance of Buffer or TypedArray. Received '+received(input)),
      {code:"ERR_INVALID_ARG_TYPE"});
  }
  // The Node API converts each typed array element into one wire octet.
  const octets = input instanceof Uint8Array ? input : Uint8Array.from(input as unknown as ArrayLike<number>);
  if (octets.length % 6) {
    throw Object.assign(new RangeError("Packed settings length must be a multiple of six"),
      {code:"ERR_HTTP2_INVALID_PACKED_SETTINGS_LENGTH"});
  }
  const bytes=new DataView(octets.buffer,octets.byteOffset,octets.byteLength);
  const result: Settings={};
  for (let index=0;index<bytes.byteLength;index+=6) {
    const id=bytes.getUint16(index);
    const key=fields.get(id);
    const value=bytes.getUint32(index+2);
    if (!key) (result.customSettings ??= {})[id]=value;
    else if (key==="enablePush" || key==="enableConnectProtocol") result[key]=Boolean(value);
    else {
      result[key]=value;
      if (id===6) result.maxHeaderSize=value;
    }
  }
  if (options?.validate) {
    const custom = Object.entries(result.customSettings ?? {});
    if (custom.length > 10) {
      throw Object.assign(new RangeError("Too many custom settings"),{code:"ERR_HTTP2_TOO_MANY_CUSTOM_SETTINGS"});
    }
    for (const [key,value] of custom) {
      const id=Number(key);
      if (!Number.isInteger(id) || id<0 || id>0xffff) throw invalid("customSettings:id",id);
      if (!Number.isInteger(value) || value<0 || value>0xffffffff) throw invalid("customSettings:value",value);
    }
    for (const key of ["headerTableSize","initialWindowSize","maxFrameSize","maxConcurrentStreams",
      "maxHeaderListSize","maxHeaderSize","enablePush","enableConnectProtocol"] as const) {
      const value=result[key];
      if (value !== undefined) check(key,value);
    }
  }
  return result;
}

// Use the packed representation for all transports. The host independently
// enforces codec and resource limits before touching an h2 builder.
export function packSessionSettings(settings: Settings | undefined, server: boolean): string {
  const packed = getPackedSettings(settings);
  for (let offset = 0; offset < packed.length; offset += 6) {
    const id = packed.readUInt16BE(offset);
    const value = packed.readUInt32BE(offset + 2);
    if (!fields.has(id) || (server ? id === 2 : id === 8) ||
        (id === 1 && value > 4096) || (id === 3 && server && value > 32) ||
        ((id === 5 || id === 6) && value > 32768)) {
      throw Object.assign(new Error("Unsupported HTTP/2 session setting: " + (fields.get(id) ?? id)),
        {code: "ENOTSUP"});
    }
  }
  return packed.toString("base64");
}


export type SessionUpdate = PingEvent | {localSettings:Settings} | {remoteSettings:Settings} | {settingsError:true};
export type SettingsCallback = (error:Error|null, settings?:Settings, duration?:number) => void;
type Owner = {type:number; closed:boolean; connecting:boolean; destroyed:boolean; emit(event:string, value:unknown):boolean};
type Send = (key:string, value:number|boolean) => void;
type Pending = {key:string; value:number|boolean|undefined; callback:SettingsCallback|undefined; start:number};

function canceled() {
  return Object.assign(new Error("HTTP/2 settings canceled"), {code:"ERR_HTTP2_SETTINGS_CANCEL"});
}

export type SessionLimits = {maxOutstandingPings?:number; maxOutstandingSettings?:number};

export function sessionLimits(options:SessionLimits): Required<SessionLimits> {
  // Normalize as in Node’s Uint32 option buffer. Applications may only lower the host limits.
  const pings = options.maxOutstandingPings;
  const settings = options.maxOutstandingSettings;
  return {
    maxOutstandingPings: typeof pings === "number" ? Math.min(10, pings >>> 0) : 10,
    maxOutstandingSettings: typeof settings === "number" ?
      Math.max(1, Math.min(10, Math.max(1, settings) >>> 0)) : 10,
  };
}

export class SessionControl {
  readonly pings:SessionPings;
  readonly #maxOutstandingSettings:number;
  // Keep authoritative values apart from the mutable snapshots handed out
  // to listeners. A user edit must never affect the next outbound frame.
  #local = getDefaultSettings();
  #remote = getDefaultSettings();
  #localView: Settings | undefined;
  #remoteView: Settings | undefined;
  #initial = true;
  #connectionWindow: number | undefined;
  #active: Pending | undefined;
  #queued: Pending[] = [];

  constructor(private readonly owner:Owner, private readonly send:Send, options:SessionLimits = {}) {
    const limits = sessionLimits(options);
    this.#maxOutstandingSettings = limits.maxOutstandingSettings;
    this.pings = new SessionPings(owner, () => send("ping", true), limits.maxOutstandingPings);
  }

  get pushEnabled() { return this.#remote.enablePush; }
  get pending() {
    return !this.owner.destroyed && (this.#initial || !!this.#active || this.#queued.length > 0);
  }
  get local(): Settings {
    if (this.owner.connecting || this.owner.destroyed) return {};
    return this.#localView ??= Object.assign(Object.create(null), this.#local);
  }
  get remote(): Settings {
    if (this.owner.connecting || this.owner.destroyed) return {};
    return this.#remoteView ??= Object.assign(Object.create(null), this.#remote);
  }

  #check() {
    if (this.owner.destroyed) throw Object.assign(new Error("The session has been destroyed"),
      {code:"ERR_HTTP2_INVALID_SESSION"});
  }

  setWindow(size:number): void {
    this.#check();
    if (typeof size !== "number") throw Object.assign(new TypeError("Expected a numeric windowSize"),
      {code:"ERR_INVALID_ARG_TYPE"});
    if (!Number.isInteger(size) || size < 0 || size > 0x7fffffff) {
      throw Object.assign(new RangeError("Invalid windowSize"), {code:"ERR_OUT_OF_RANGE"});
    }
    if (this.owner.connecting) this.#connectionWindow = size;
    else this.send("localWindowSize", size);
  }

  connected(): void {
    if (this.#connectionWindow === undefined) return;
    const size = this.#connectionWindow;
    this.#connectionWindow = undefined;
    this.send("localWindowSize", size);
  }

  request(settings:Settings, callback?:SettingsCallback): void {
    this.#check();
    if (settings === undefined) throw Object.assign(new TypeError("Expected a settings object"),
      {code:"ERR_INVALID_ARG_TYPE"});
    const wire = getPackedSettings(settings);
    if (callback !== undefined && typeof callback !== "function") {
      throw Object.assign(new TypeError("Expected a callback"), {code:"ERR_INVALID_ARG_TYPE"});
    }
    const key = wire.length ? wire.readUInt16BE(0) : 4;
    const value = wire.length ? wire.readUInt32BE(2) : undefined;
    if (wire.length > 6 || (key !== 4 && !(key === 8 && this.owner.type === 0 && value === 1))) {
      throw Object.assign(new Error("Unsupported live HTTP/2 settings change"), {code:"ENOTSUP"});
    }
    if (this.#queued.length + Number(!!this.#active) + Number(this.#initial) >= this.#maxOutstandingSettings) {
      throw Object.assign(new Error("Too many pending settings"), {code:"ERR_HTTP2_MAX_PENDING_SETTINGS_ACK"});
    }
    this.#queued.push({key:key === 8 ? "enableConnectProtocol" : "initialWindowSize",
      value:key === 8 ? true : value, callback, start:0});
    this.#submit();
  }

  // h2 accepts one outstanding local SETTINGS frame. Serialize submissions,
  // including calls made while the initial handshake is still in progress.
  #submit() {
    if (this.owner.destroyed || this.#initial || this.#active) return;
    const next = this.#queued.shift();
    if (!next) return;
    this.#active = next;
    next.start = performance.now();
    try {
      this.send(next.key, next.value ?? this.#local.initialWindowSize);
    } catch (error) {
      this.#active = undefined;
      if (next.callback) process.nextTick(next.callback, error instanceof Error ? error : canceled());
      else process.nextTick(() => this.owner.emit("error", error));
      this.#submit();
    }
  }

  receive(update: SessionUpdate): void {
    if (this.owner.destroyed) return;
    if ("ping" in update || "pong" in update) return this.pings.receive(update);
    if ("remoteSettings" in update) {
      Object.assign(this.#remote, update.remoteSettings);
      this.#remoteView = undefined;
      this.owner.emit("remoteSettings", this.remote);
      return;
    }
    const active = this.#active;
    const callback = active?.callback;
    this.#active = undefined;
    this.#initial = false;
    try {
      if ("settingsError" in update) {
        callback?.(canceled());
        return;
      }
      Object.assign(this.#local, update.localSettings);
      this.#localView = undefined;
      const view = this.local;
      if (active && callback) callback(null, view, performance.now() - active.start);
      this.owner.emit("localSettings", view);
    } finally {
      this.#submit();
    }
  }

  cancel(): void {
    this.pings.cancel();
    if (this.#active) this.#queued.unshift(this.#active);
    this.#active = undefined;
    for (const {callback} of this.#queued.splice(0)) {
      if (callback) process.nextTick(callback, canceled());
    }
  }
}
