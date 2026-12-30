// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {inspect, types} from "node:util";
import {ReadableStream} from "./web-stream-constructors.ts";
import {received} from "./argument-errors.ts";
import {bufferBytes, typedBytes} from "./byte-view.ts";

type Part = string | ArrayBufferLike | ArrayBufferView | Blob;
type BlobOptions = {type?: string; endings?: "transparent" | "native"};
declare const __CAVETTO_CHILD__: boolean;
// Ordinary Linux Workers need the line ending, not the application's
// optional module table (which also initializes async_hooks).
const nativeEOL: string = typeof __CAVETTO_CHILD__ !== "undefined" && __CAVETTO_CHILD__
  ? "\n" : require("./optional.cjs").os.EOL;

// Validators accept raw shared storage and typed arrays, but reject DataView.
type ValidationInput = ArrayBufferLike | NodeJS.TypedArray;

function validationBytes(input: ValidationInput): Uint8Array {
  try {
    return ArrayBuffer.isView(input) ? typedBytes(input) : bufferBytes(input);
  } catch (error) {
    if (!(error instanceof TypeError)) throw error;
    throw Object.assign(new TypeError('The "input" argument must be an instance of ArrayBuffer, Buffer, or TypedArray. Received ' + received(input)),
      {code:"ERR_INVALID_ARG_TYPE"});
  }
}

export function isAscii(input: ValidationInput): boolean {
  return validationBytes(input).every(byte => byte < 128);
}

export function isUtf8(input: ValidationInput): boolean {
  const bytes = validationBytes(input);
  try {
    new TextDecoder("utf-8", {fatal: true}).decode(bytes);
    return true;
  } catch (error) {
    if (error instanceof TypeError) return false;
    throw error;
  }
}

import {storage, registerBlobCopier, type Segment} from "./blob-storage.ts";
function isObject(value: unknown) {
  return value !== null && (typeof value === "object" || typeof value === "function");
}

// Test stored Blob identity without walking a text part's prototype chain.
function isBlob(part: Part): part is Blob {
  return typeof part === "object" && part !== null && storage.has(part);
}

function invalidSequence(): never {
  throw Object.assign(new TypeError("Value cannot be converted to sequence."), {code:"ERR_INVALID_ARG_TYPE"});
}

// Web IDL consumes the sequence and converts text before reading options.
// Binary parts stay live until the constructor copies their bytes.
function blobParts(parts: Iterable<Part>): Part[] {
  if (!isObject(parts)) invalidSequence();
  const method = parts[Symbol.iterator];
  if (typeof method !== "function") invalidSequence();
  const iterator = Reflect.apply(method, parts, []);
  const next = isObject(iterator) && iterator.next;
  if (typeof next !== "function") invalidSequence();
  // Node reads next once. Conversion failures propagate directly
  // and leave the iterator open.
  const result: Part[] = [];
  for (;;) {
    const step = Reflect.apply(next, iterator, []);
    if (!isObject(step)) invalidSequence();
    if (step.done) return result;
    const part = step.value;
    if (typeof part === "symbol") {
      throw Object.assign(new TypeError(`Value[${result.length}] is a Symbol and cannot be converted to a string.`),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    const binary = isBlob(part) || ArrayBuffer.isView(part) || types.isAnyArrayBuffer(part);
    result.push(binary ? part : `${part}`);
  }
}

// Each segment is immutable. File segments revalidate the descriptor on every read.
let blobType: (value: Blob) => string;
export class Blob {
  readonly #type: string;
  static { blobType = value => value.#type; }
  constructor(parts: Iterable<Part> = [], options: BlobOptions = {}) {
    const sources = blobParts(parts);
    if (options != null && !isObject(options)) {
      throw Object.assign(new TypeError('The "options" argument must be a dictionary. Received ' + received(options)),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    const {endings = "transparent", type = ""} = options ?? {};
    const mode = `${endings}`;
    if (mode !== "transparent" && mode !== "native") {
      throw Object.assign(new TypeError("The property 'options.endings' is invalid. Received " + inspect(mode)),
        {code:"ERR_INVALID_ARG_VALUE"});
    }
    // Finish slicing before taking ownership. A later slice can observe
    // an earlier result, or throw while its buffer is still attached.
    const prepared = sources.map(part => typeof part === "string" || isBlob(part) ? part : slicePart(part));
    const segments: Segment[] = [];
    for (const part of prepared) {
      if (isBlob(part)) {
        for (const segment of storage.get(part)!) segments.push(segment);
      } else {
        const bytes = typeof part === "string"
          ? Buffer.from(mode === "native" ? part.replace(/\r\n|[\r\n]/g, nativeEOL) : part)
          : takeBytes(part);
        // Keep segment reads independent of a typed array's species.
        const {buffer, byteOffset} = bytes;
        segments.push({file:false, size:bytes.length,
          read:(offset,n) => new Uint8Array(buffer,byteOffset + offset,n)});
      }
    }
    const mime = `${type}`;
    this.#type = /[^ -~]/.test(mime) ? "" : mime.toLowerCase();
    storage.set(this,segments);
  }
  get size() { return storage.get(this)!.reduce((sum,item)=>sum+item.size,0); }
  get type() { return this.#type; }
  get [Symbol.toStringTag]() { return "Blob"; }
  *#chunks() {
    for (const piece of storage.get(this)!) {
      if (!piece.size && piece.file) piece.read(0,0);
      for (let i=0;i<piece.size;i+=65536)
        yield piece.read(i,Math.min(65536,piece.size-i));
    }
  }
  async #readArrayBuffer() {
    const size = storage.get(this)!.reduce((sum,item)=>sum+item.size,0);
    const buffer = new Uint8Array(size);
    let offset = 0;
    for (const piece of this.#chunks()) {
      buffer.set(piece,offset);
      offset += piece.length;
    }
    return buffer.buffer;
  }
  async bytes() { return new Uint8Array(await this.#readArrayBuffer()); }
  arrayBuffer() { return this.#readArrayBuffer(); }
  async text() { return new TextDecoder().decode(await this.#readArrayBuffer()); }
  slice(start=0, end?: number, type = "") {
    const size = storage.get(this)!.reduce((sum,item)=>sum+item.size,0);
    const normalize = (v:number) => {
      const value = +v || 0;
      const lower = Math.floor(value);
      const n = value - lower === 0.5 && lower % 2 === 0 ? lower : Math.round(value);
      return n < 0 ? Math.max(0,size+n) : Math.min(size,n);
    };
    const first = normalize(start), last = end === undefined ? size : normalize(end);
    const segments: Segment[] = [];
    let position = 0;
    for (const part of storage.get(this)!) {
      const offset = Math.max(0,first-position);
      const length = Math.min(last-position,part.size)-offset;
      if (length > 0) segments.push({file:part.file,size:length,read:(i,n)=>part.read(i+offset,n)});
      position += part.size;
    }
    const result = new Blob([],{type});
    storage.set(result,segments);
    return result;
  }
  stream() {
    const parts = this.#chunks();
    let cancelled = false;
    return new ReadableStream({
      type: "bytes",
      async pull(controller) {
        while (!cancelled && (controller.desiredSize ?? -1) >= 0) {
          const next = parts.next();
          if (next.done) {
            controller.close();
            controller.byobRequest?.respond(0);
            return;
          }
          controller.enqueue(new Uint8Array(next.value));
          await new Promise<void>(resolve => {
            if (typeof setImmediate === "function") setImmediate(resolve);
            else queueMicrotask(resolve);
          });
        }
      },
      cancel() {
        cancelled = true;
        parts.return(undefined);
      },
    }, {highWaterMark: 0});
  }
  textStream() {
    const decoder = new TextDecoder();
    const parts = this.#chunks();
    return new ReadableStream<string>({
      pull(controller) {
        // A chunk can end midway through a UTF-8 scalar. Keep reading until
        // we have text or EOF so that a pending reader is always settled.
        for (;;) {
          const next = parts.next();
          const text = next.done ? decoder.decode() : decoder.decode(next.value,{stream:true});
          if (text) controller.enqueue(text);
          if (next.done) controller.close();
          if (text || next.done) return;
        }
      },
    });
  }
}

const sharedGrowable = typeof SharedArrayBuffer === "undefined" ? undefined :
  Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype, "growable")?.get;

function slicePart(part: ArrayBufferLike | ArrayBufferView): Uint8Array {
  // Capture the range before looking up slice. Its getter may resize the
  // buffer, and the built-in slice can run a user-defined species constructor.
  const {buffer, byteOffset, byteLength} = ArrayBuffer.isView(part) ? part : new Uint8Array(part);
  const slice = buffer.slice;
  const result = Reflect.apply(slice, buffer, [byteOffset, byteOffset + byteLength]);
  const bytes = new Uint8Array(result);
  // Node 24 rejects two empty, fixed shared stores in its native slice.
  // Read the internal growable flag without consulting a shadowing property.
  if (!byteLength && !bytes.length && types.isSharedArrayBuffer(buffer) &&
      slice === SharedArrayBuffer.prototype.slice && types.isSharedArrayBuffer(result) &&
      !new Uint8Array(buffer).length && !sharedGrowable?.call(buffer) && !sharedGrowable?.call(result)) {
    throw new TypeError("SharedArrayBuffer subclass returned this from species constructor");
  }
  return bytes;
}

const transfer = Reflect.get(ArrayBuffer.prototype, "transfer") as ((this: ArrayBuffer) => ArrayBuffer) | undefined;

function takeBytes(bytes: Uint8Array): Uint8Array {
  // An overridden slice can retain its output. Move the entire ordinary
  // backing store as Node does, and snapshot shared or non-movable data.
  const {buffer} = bytes;
  if (transfer && types.isArrayBuffer(buffer)) {
    let moved: ArrayBuffer;
    try {
      moved = transfer.call(buffer);
    } catch (error) {
      if (!(error instanceof TypeError)) throw error;
      return new Uint8Array(bytes);
    }
    return new Uint8Array(moved);
  }
  return new Uint8Array(bytes);
}

export class File extends Blob {
  readonly #name: string;
  readonly #lastModified: number;
  static {
    registerBlobCopier((value, parts) => {
      const type = blobType(value as Blob);
      const copy = #name in value
        ? new File([], value.#name, {type, lastModified:value.#lastModified})
        : new Blob([], {type});
      // Only immutable memory segments reach this point. Do not call a
      // caller-supplied slice, iterator or metadata getter on the source.
      storage.set(copy, parts);
      return copy;
    });
  }
  constructor(parts: Iterable<Part>, name: string, options: BlobOptions & {lastModified?: number} = {}) {
    if (arguments.length < 2) throw Object.assign(new TypeError('The "fileBits" and "fileName" arguments must be specified'), {code:"ERR_MISSING_ARGS"});
    super(parts, options);
    const modified = options?.lastModified;
    const time = modified === undefined ? Date.now() : +modified;
    this.#lastModified = Number.isNaN(time) ? 0 : time;
    this.#name = `${name}`.replace(/[\uD800-\uDFFF]/gu,"\uFFFD");
  }
  get name() { return this.#name; }
  get lastModified() { return this.#lastModified; }
  override get [Symbol.toStringTag]() { return "File"; }
  [Symbol.for("nodejs.util.inspect.custom")](depth:number, options:object, inspect:(arg:unknown,opts:object)=>string) {
    if (depth < 0) return "[File]";
    return "File " + inspect({size:this.size, type:this.type, name:this.name, lastModified:this.lastModified},options);
  }
}
for (const key of ["name","lastModified"]) Object.defineProperty(File.prototype,key,{enumerable:true});
for (const [name,cls] of Object.entries({File,Blob})) Object.defineProperty(cls,"name",{value:name});
