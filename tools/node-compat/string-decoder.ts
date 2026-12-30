// Spec: docs/specs/node-compat.md
import {Buffer} from "buffer";
import {received} from "./argument-errors.ts";
import {dataBytes, typedBytes} from "./byte-view.ts";

const typedArrayTag = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag)!.get!;

function normalize(value: string) {
  if (value == null || value === "") return "utf8";
  const name = String(value).toLowerCase();
  switch (name) {
    case "utf8": case "utf-8": return "utf8";
    case "utf16le": case "utf-16le": case "ucs2": case "ucs-2": return "utf16le";
    case "binary": return "latin1";
    case "ascii": case "base64": case "base64url": case "hex": case "latin1": return name;
    default: throw Object.assign(new TypeError("Unknown encoding: " + String(value)), {code:"ERR_UNKNOWN_ENCODING"});
  }
}

// Save only the suffix whose length is known but which is still missing
// bytes. Invalid sequences are decoded by the same codec as Buffer.toString.
function suffix(data: Buffer, encoding: BufferEncoding): [number,number] {
  const size = data.length;
  if (encoding === "base64" || encoding === "base64url") return [size % 3,3];
  if (encoding === "utf16le") {
    if (size % 2 !== 0) return [1,2];
    if (size && (data[size-1]! & 0xfc) === 0xd8) return [2,4];
  }
  if (encoding === "utf8") {
    for (let n=1; n<=Math.min(3,size); n++) {
      const lead = data[size-n]!;
      if ((lead & 0xc0) === 0x80) continue;
      const width = (lead & 0xe0) === 0xc0 ? 2 : (lead & 0xf0) === 0xe0 ? 3 : (lead & 0xf8) === 0xf0 ? 4 : 0;
      if (width > n) return [n,width];
      break;
    }
  }
  return [0,0];
}

function invalidInput(input: unknown) {
  return Object.assign(new TypeError('The "buf" argument must be an instance of Buffer, TypedArray, or DataView. Received '+received(input)), {code:"ERR_INVALID_ARG_TYPE"});
}
class Decoder {
  readonly encoding: BufferEncoding;
  // Node exposes the four-byte view, plus need, held and encoding in its backing store.
  // Keep private counts independent from writes to that public memory.
  readonly #buf = Buffer.alloc(7);
  readonly #lastChar = this.#buf.subarray(0,4);
  #held = 0;
  #total = 0;
  constructor(encoding = "utf8") { this.encoding = normalize(encoding); this.#sync(); }
  #sync() {
    this.#buf[4] = this.#total - this.#held;
    this.#buf[5] = this.#held;
    this.#buf[6] = ENCODINGS[this.encoding]!;
  }
  get lastChar() { return this.#lastChar.subarray(0); }
  get lastNeed() { return this.#total - this.#held; }
  get lastTotal() { return this.#total; }
  write(input: ArrayBufferView): string {
    const bytes = typedArrayTag.call(input) === undefined ? dataBytes(input) : typedBytes(input);
    if (!bytes.byteLength) return "";
    let data = Buffer.from(bytes.buffer,bytes.byteOffset,bytes.byteLength);
    let prefix = "";
    if (this.#held) {
      const count = Math.min(this.#total - this.#held,data.length);
      let used = 0;
      for (;used<count;used++) {
        const byte = data[used]!;
        if (this.encoding === "utf8" && (byte & 0xc0) !== 0x80) break;
        this.#lastChar[this.#held++] = byte;
      }
      if (used === count && (this.#total - this.#held)) {
        this.#sync();
        return "";
      }
      prefix = this.#flush();
      data = data.subarray(used);
    }
    const [held,total] = suffix(data,this.encoding);
    const end = data.length - held;
    if (held) {
      this.#held = held;
      this.#total = total;
      this.#lastChar.set(data.subarray(end));
      this.#sync();
    }
    return prefix + data.toString(this.encoding,0,end);
  }
  #flush() {
    const result = this.#lastChar.toString(this.encoding,0,this.#held);
    this.reset();
    return result;
  }
  finish(result: string) {
    return this.#held ? result + this.#flush() : result;
  }
  reset() {
    this.#held = this.#total = 0;
    this.#sync();
  }
}
const ENCODINGS: Record<string, number> = {ascii:0, utf8:1, base64:2, utf16le:3, latin1:4, hex:5, base64url:7};
// Node also accepts StringDecoder.call(existingReceiver, encoding).
const states = new WeakMap<object, Decoder>();
export function StringDecoder(this: object, encoding?: string) {
  const state = new Decoder(encoding);
  states.set(this,state);
  Object.assign(this,{encoding:state.encoding});
}
Object.defineProperty(StringDecoder,"name",{value:"StringDecoder"});
function stateOf(receiver:object) {
  const state = states.get(receiver);
  if (!state) throw Object.assign(new TypeError('Value of "this" must be of type StringDecoder'),{code:"ERR_INVALID_THIS"});
  return state;
}
for (const key of ["lastChar","lastNeed","lastTotal"] as const) {
  Object.defineProperty(StringDecoder.prototype,key,{enumerable:true, configurable:true, get() {
    const state = states.get(this);
    if (!state) throw new TypeError('Value of "this" must be of type StringDecoder');
    return state[key];
  }});
}
type DecoderReceiver = {write(input: ArrayBufferView | string): string};
Object.assign(StringDecoder.prototype,{
  write(this:object, input:ArrayBufferView | string) {
    if (typeof input === "string") return input;
    if (!ArrayBuffer.isView(input)) throw invalidInput(input);
    return stateOf(this).write(input);
  },
  end(this: DecoderReceiver, input?: ArrayBufferView | string) {
    const result = input === undefined ? "" : this.write(input);
    const state = states.get(this);
    if (!state) throw new TypeError('Value of "this" must be of type StringDecoder');
    return state.finish(result);
  },
  text(this: DecoderReceiver, input: Uint8Array | string, offset: number) {
    stateOf(this).reset();
    return this.write(input.slice(offset));
  }
});
