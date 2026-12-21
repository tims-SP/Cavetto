// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";

function invalid(reason: string): never {
  throw Object.assign(new TypeError(reason), {code: "ERR_INVALID_ARG_VALUE"});
}

export function convertALPNProtocols(protocols: unknown, target: {ALPNProtocols?: Buffer}) {
  if (Array.isArray(protocols)) {
    const entries = protocols.map((name, index) => {
      if (typeof name !== "string" || !name) invalid("Expected a non-empty protocol at index " + index);
      const length = Buffer.byteLength(name);
      if (length > 255) {
        throw Object.assign(new RangeError("The byte length of the protocol at index "+index+" exceeds the maximum length. It must be <= 255. Received "+length), {code: "ERR_OUT_OF_RANGE"});
      }
      const entry = Buffer.alloc(length + 1);
      entry[0] = length;
      entry.write(name, 1);
      return entry;
    });
    target.ALPNProtocols = Buffer.concat(entries);
  } else if (ArrayBuffer.isView(protocols)) {
    const bytes = Buffer.from(new Uint8Array(protocols.buffer, protocols.byteOffset, protocols.byteLength));
    for (let offset = 0; offset < bytes.length;) {
      const length = bytes[offset++];
      if (!length || offset + length > bytes.length) invalid("Empty or truncated ALPN protocol");
      offset += length;
    }
    target.ALPNProtocols = bytes;
  }
}

export function alpnWire(protocols: unknown): number[] | null {
  if (protocols === undefined || protocols === null) return null;
  const target: {ALPNProtocols?: Buffer} = {};
  convertALPNProtocols(protocols, target);
  const bytes = target.ALPNProtocols;
  if (!bytes || bytes.length === 0) return null;
  return Array.from(bytes);
}
