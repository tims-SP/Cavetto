// Spec: docs/specs/node-compat.md
import {
  TextEncoder as Encoder, TextDecoder as Decoder, TextEncoderStream as EncodingStream
} from "@exodus/bytes/encoding.js";
import {received} from "./argument-errors.ts";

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

const dataViewLength = Object.getOwnPropertyDescriptor(DataView.prototype, "byteLength")!.get!;
function emptyChunk(input: AllowSharedBufferSource): boolean {
  // A typed array reports zero length after transfer. The DataView getter
  // throws if its buffer was detached or shrank past the end of the view.
  if (ArrayBuffer.isView(input) && typedArrayName.call(input) === undefined) {
    try { return dataViewLength.call(input) === 0; }
    catch (error) {
      if (!(error instanceof TypeError)) throw error;
      return true;
    }
  }
  return input.byteLength === 0;
}

export class TextDecoder {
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
    const settings = optionsObject(options);
    if (input !== undefined && !ArrayBuffer.isView(input) && !(input instanceof ArrayBuffer) &&
        !(typeof SharedArrayBuffer !== "undefined" && input instanceof SharedArrayBuffer)) {
      const message = options?.stream ?
        'The "input" argument must be an instance of ArrayBuffer or ArrayBufferView. Received ' + received(input) :
        'The "input" argument must be an instance of SharedArrayBuffer, ArrayBuffer or ArrayBufferView.';
      throw Object.assign(new TypeError(message), {code:"ERR_INVALID_ARG_TYPE"});
    }
    // The codec must still process an empty chunk to flush a final partial character.
    if (input !== undefined && emptyChunk(input)) input = undefined;
    try { return codec.decode(input,settings); }
    catch (error) {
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
