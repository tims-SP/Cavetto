// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {Blob} from "./binary.ts";

const Uint8ArrayCtor = globalThis.Uint8Array;
const Decoder = globalThis.TextDecoder;
const parse = JSON.parse;

// Both Blob and TextDecoder accept the byte range of a view, including a
// DataView or a non-byte typed array. Preserve that range across chunks.
type Chunk = string | ArrayBuffer | ArrayBufferView;
type Input = AsyncIterable<Chunk> | Iterable<Chunk>;

export async function blob(stream: Input): Promise<Blob> {
  const parts = [];
  for await (const chunk of stream) parts.push(chunk);
  return new Blob(parts);
}

export async function arrayBuffer(stream: Input): Promise<ArrayBuffer> {
  return (await blob(stream)).arrayBuffer();
}

export async function bytes(stream: Input): Promise<Uint8Array> {
  return new Uint8ArrayCtor(await arrayBuffer(stream));
}

export async function buffer(stream: Input): Promise<Buffer> {
  return Buffer.from(await arrayBuffer(stream));
}

export async function text(stream: Input): Promise<string> {
  const decoder = new Decoder();
  let output = "";
  for await (const chunk of stream) {
    output += typeof chunk === "string" ? chunk : decoder.decode(chunk, {stream: true});
  }
  return output + decoder.decode();
}

export async function json(stream: Input): Promise<unknown> {
  return parse(await text(stream));
}
