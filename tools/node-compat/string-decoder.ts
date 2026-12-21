// Spec: docs/specs/node-compat.md
import {Buffer} from "buffer";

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

class Decoder {
  readonly encoding: BufferEncoding;
  readonly #scratch = Buffer.alloc(4);
  #held = 0;
  #total = 0;
  constructor(encoding = "utf8") { this.encoding = normalize(encoding); }
  get lastChar() { return this.#scratch.subarray(0); }
  get lastNeed() { return this.#total - this.#held; }
  get lastTotal() { return this.#total; }
  write(input: ArrayBufferView | string): string {
    if (typeof input === "string") return input;
    if (!(#scratch in this)) throw Object.assign(new TypeError("Value of this must be of type StringDecoder"), {code:"ERR_INVALID_THIS"});
    if (!ArrayBuffer.isView(input)) {
      throw Object.assign(new TypeError('The "buf" argument must be an instance of Buffer, TypedArray, or DataView. Received '+String(input)), {code:"ERR_INVALID_ARG_TYPE"});
    }
    if (!input.byteLength) return "";
    let data = Buffer.from(input.buffer,input.byteOffset,input.byteLength);
    let prefix = "";
    if (this.#held) {
      const count = Math.min(this.lastNeed,data.length);
      let used = 0;
      for (;used<count;used++) {
        const byte = data[used]!;
        if (this.encoding === "utf8" && (byte & 0xc0) !== 0x80) break;
        this.#scratch[this.#held++] = byte;
      }
      if (used === count && this.lastNeed) return "";
      prefix = this.#flush();
      data = data.subarray(used);
    }
    const [held,total] = suffix(data,this.encoding);
    const end = data.length - held;
    if (held) {
      this.#held = held;
      this.#total = total;
      this.#scratch.set(data.subarray(end));
    }
    return prefix + data.toString(this.encoding,0,end);
  }
  #flush() {
    const result = this.#scratch.toString(this.encoding,0,this.#held);
    this.#held = this.#total = 0;
    return result;
  }
  end(input?: ArrayBufferView | string) {
    return (input === undefined ? "" : this.write(input)) + this.#flush();
  }
  text(input: Uint8Array, offset: number) {
    this.#held = this.#total = 0;
    return this.write(input.subarray(offset));
  }
}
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
  Object.defineProperty(StringDecoder.prototype,key,{enumerable:true, configurable:true, get() {return stateOf(this)[key];}});
}
Object.assign(StringDecoder.prototype,{
  write(this:object, input:ArrayBufferView | string) {return stateOf(this).write(input);},
  end(this:object, input?:ArrayBufferView | string) {return stateOf(this).end(input);},
  text(this:object, input:Uint8Array, offset:number) {return stateOf(this).text(input,offset);}
});
