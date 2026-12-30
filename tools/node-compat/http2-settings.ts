// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {received} from "./argument-errors.ts";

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
export function getUnpackedSettings(input: ArrayBufferView, options: {validate?: boolean} = {}) {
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
      if (options.validate) check(key,value);
      result[key]=value;
      if (id===6) result.maxHeaderSize=value;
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

export type SettingsUpdate = {localSettings:Settings} | {remoteSettings:Settings};
type Owner = {connecting:boolean; destroyed:boolean; emit(event:string, value:Settings):boolean};

export class SessionSettings {
  #local: Settings | undefined;
  #remote: Settings | undefined;
  pending = true;

  constructor(private readonly owner: Owner) {}

  get local(): Settings {
    if (this.owner.connecting || this.owner.destroyed) return {};
    return this.#local ??= getDefaultSettings();
  }
  get remote(): Settings {
    if (this.owner.connecting || this.owner.destroyed) return {};
    return this.#remote ??= getDefaultSettings();
  }

  receive(update: SettingsUpdate): void {
    if (this.owner.destroyed) return;
    if ("localSettings" in update) {
      this.pending = false;
      this.#local = Object.assign(getDefaultSettings(), this.#local, update.localSettings);
      this.owner.emit("localSettings", this.#local);
    } else {
      this.#remote = Object.assign(getDefaultSettings(), this.#remote, update.remoteSettings);
      this.owner.emit("remoteSettings", this.#remote);
    }
  }
}
