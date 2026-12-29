// Spec: docs/specs/node-compat.md
import {
  TextEncoder as Encoder, TextDecoder as Decoder, TextEncoderStream as EncodingStream
} from "@exodus/bytes/encoding.js";
import {received} from "./argument-errors.ts";
import {bufferBytes, dataBytes, typedBytes} from "./byte-view.ts";

// Read the intrinsic TypedArray brand across realms. Neither an own
// Symbol.toStringTag nor a clamped byte view is a Uint8Array destination.
const typedArrayName = (() => {
  const getter = Object.getOwnPropertyDescriptor(
    Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag
  )?.get;
  if (!getter) throw new TypeError("Missing TypedArray brand getter");
  return getter;
})();
const custom = Symbol.for("nodejs.util.inspect.custom");
function invalidThis(name: string): never {
  throw Object.assign(new TypeError('Value of "this" must be of type '+name), {code:"ERR_INVALID_THIS"});
}
function optionsObject<T extends object>(options:T | null) {
  if (typeof options !== "object") {
    throw Object.assign(new TypeError('The "options" argument must be of type object.'), {code:"ERR_INVALID_ARG_TYPE"});
  }
  return options ?? {};
}

export class TextEncoder {
  readonly #codec = new Encoder();
  get encoding() {
    if (!this || typeof this !== "object" || !(#codec in this)) invalidThis("TextEncoder");
    return this.#codec.encoding;
  }
  get [Symbol.toStringTag]() { return "TextEncoder"; }
  encode(text = "") {
    if (!this || typeof this !== "object" || !(#codec in this)) invalidThis("TextEncoder");
    return this.#codec.encode(text);
  }
  encodeInto(text: string, destination: Uint8Array) {
    if (!this || typeof this !== "object" || !(#codec in this)) invalidThis("TextEncoder");
    if (typeof text !== "string" || typedArrayName.call(destination) !== "Uint8Array") {
      const message = typeof text !== "string"
        ? 'The "src" argument must be of type string'
        : 'The "dest" argument must be an instance of Uint8Array';
      throw Object.assign(new TypeError(message), {code: "ERR_INVALID_ARG_TYPE"});
    }
    return this.#codec.encodeInto(text,destination);
  }
  [custom]() {
    if (!this || typeof this !== "object" || !(#codec in this)) invalidThis("TextEncoder");
    return "{ encoding: '"+this.encoding+"' }";
  }
}

function decoderInput(input: AllowSharedBufferSource, exposed: boolean): Uint8Array | undefined {
  if (!ArrayBuffer.isView(input)) return bufferBytes(input);
  // Node reopens views for its single-byte fast path and streaming UTF-8.
  // If the range is unreadable, keep the pending bytes until flush.
  if (exposed) {
    try { return new Uint8Array(input.buffer, input.byteOffset, input.byteLength); }
    catch { return undefined; }
  }
  if (typedArrayName.call(input) !== undefined) return typedBytes(input);
  // Detached or out-of-bounds DataViews throw on byteLength. Decode an
  // empty chunk so the codec, not the adapter, decides whether to flush.
  try { return dataBytes(input); }
  catch (error) {
    if (!(error instanceof TypeError)) throw error;
    return undefined;
  }
}

// A final UTF-8 view takes Node's one-shot path only at a character
// boundary. The codec owns all buffered bytes. For choosing the input
// range, at most three trailing bytes can affect the next call.
type Utf8Prefix = {lead: number; missing: number};

function utf8Prefix(bytes: Uint8Array | undefined, previous?: Utf8Prefix): Utf8Prefix | undefined {
  if (!bytes?.length) return previous;
  let lead = previous?.lead ?? 0;
  let missing = previous?.missing ?? 0;
  for (let i = Math.max(0, bytes.length - 3); i < bytes.length; i++) {
    const byte = bytes[i];
    if (byte === undefined) return;
    if (byte >= 0xc2 && byte <= 0xf4) {
      lead = byte;
      missing = byte < 0xe0 ? 1 : byte < 0xf0 ? 2 : 3;
    } else {
      // Overlong forms, surrogates and code points above U+10FFFF
      // are already invalid. They cannot continue in the next chunk.
      const min = lead === 0xe0 ? 0xa0 : lead === 0xf0 ? 0x90 : 0x80;
      const max = lead === 0xed ? 0x9f : lead === 0xf4 ? 0x8f : 0xbf;
      missing = missing && byte >= min && byte <= max ? missing - 1 : 0;
      lead = 0;
    }
  }
  return missing ? {lead, missing} : undefined;
}

export class TextDecoder {
  #prefix: Utf8Prefix | undefined;
  readonly #codec: globalThis.TextDecoder;
  constructor(label = "utf-8", options: TextDecoderOptions | null = {}) {
    const settings = optionsObject(options);
    const name = `${label}`;
    try {
      this.#codec = new Decoder(name,settings);
    } catch (error) {
      if (!(error instanceof RangeError)) throw error;
      throw Object.assign(new RangeError('The "'+name+'" encoding is not supported'), {code:"ERR_ENCODING_NOT_SUPPORTED"});
    }
  }
  static #get(value: TextDecoder) {
    if (!value || typeof value !== "object" || !(#codec in value)) invalidThis("TextDecoder");
    return value.#codec;
  }
  get encoding() { return TextDecoder.#get(this).encoding; }
  get fatal() { return TextDecoder.#get(this).fatal; }
  get ignoreBOM() { return TextDecoder.#get(this).ignoreBOM; }
  get [Symbol.toStringTag]() { return "TextDecoder"; }
  decode(input?: AllowSharedBufferSource, options: TextDecodeOptions | null = {}) {
    const codec = TextDecoder.#get(this);
    optionsObject(options);
    // The Windows-1252 fast path (including ascii and latin1) validates
    // the options object without reading stream, even on invalid input.
    const windows = codec.encoding === "windows-1252";
    const stream = !windows && !!options?.stream;
    const utf8 = codec.encoding === "utf-8";
    const exposed = windows || (utf8 && (stream || !!this.#prefix));
    let bytes: Uint8Array | undefined;
    try {
      if (input !== undefined) bytes = decoderInput(input, exposed);
    } catch (error) {
      if (!(error instanceof TypeError)) throw error;
      const arg = codec.encoding === "utf-8" ? "list" : "input";
      const message = exposed ?
        'The "input" argument must be an instance of ArrayBuffer or ArrayBufferView. Received ' + received(input) :
        'The "'+arg+'" argument must be an instance of SharedArrayBuffer, ArrayBuffer or ArrayBufferView.';
      throw Object.assign(new TypeError(message), {code:"ERR_INVALID_ARG_TYPE"});
    }
    try {
      const text = codec.decode(bytes,{stream});
      this.#prefix = utf8 && stream ? utf8Prefix(bytes, this.#prefix) : undefined;
      return text;
    } catch (error) {
      this.#prefix = undefined;
      if (!(error instanceof TypeError) || !codec.fatal) throw error;
      throw Object.assign(new TypeError("The encoded data was not valid for encoding "+codec.encoding), {code:"ERR_ENCODING_INVALID_ENCODED_DATA"});
    }
  }
  [custom](depth: number, options: {showHidden?: boolean}) {
    const {encoding, fatal, ignoreBOM} = TextDecoder.#get(this);
    if (depth < 0) return "[TextDecoder]";
    const entries = ["encoding: '"+encoding+"'","fatal: "+fatal,"ignoreBOM: "+ignoreBOM];
    if (!options.showHidden) return "TextDecoder { "+entries.join(", ")+" }";
    entries.push("Symbol(flags): "+(Number(fatal)*2 + Number(ignoreBOM)*4),"Symbol(handle): undefined");
    return "TextDecoder {\n  "+entries.join(",\n  ")+"\n}";
  }
}

export class TextEncoderStream {
  readonly #stream = new EncodingStream();
  get encoding() { return this.#stream.encoding; }
  get readable() { return this.#stream.readable; }
  get writable() { return this.#stream.writable; }
  get [Symbol.toStringTag]() { return "TextEncoderStream"; }
}

export class TextDecoderStream {
  readonly #decoder: TextDecoder;
  readonly #stream: TransformStream<AllowSharedBufferSource,string>;
  constructor(label = "utf-8", options: TextDecoderOptions | null = {}) {
    const decoder = this.#decoder = new TextDecoder(label,options);
    this.#stream = new TransformStream({
      transform(chunk,controller) {
        // A written undefined chunk is invalid. Only flush may omit input.
        if (chunk === undefined) {
          const message = 'The "chunk" argument must be of type string. Received undefined';
          throw Object.assign(new TypeError(message), {code:"ERR_INVALID_ARG_TYPE"});
        }
        const text = decoder.decode(chunk,{stream:true});
        if (text) controller.enqueue(text);
      },
      flush(controller) {
        const text = decoder.decode();
        if (text) controller.enqueue(text);
      }
    });
  }
  get encoding() { return this.#decoder.encoding; }
  get fatal() { return this.#decoder.fatal; }
  get ignoreBOM() { return this.#decoder.ignoreBOM; }
  get readable() { return this.#stream.readable; }
  get writable() { return this.#stream.writable; }
  get [Symbol.toStringTag]() { return "TextDecoderStream"; }
}

for (const [name,cls] of Object.entries({TextEncoder,TextDecoder,TextEncoderStream,TextDecoderStream})) {
  Object.defineProperty(cls,"name",{value:name});
  for (const key of Object.getOwnPropertyNames(cls.prototype)) {
    if (key !== "constructor") Object.defineProperty(cls.prototype,key,{enumerable:true});
  }
}
