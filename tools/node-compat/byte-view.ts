// Spec: docs/specs/node-compat.md
// Codecs and byte validators read the actual byte range even for subclasses.
// Use the appropriate intrinsic getters so a validator still rejects DataView.
function viewReader(prototype: object) {
  const lengthOf = Object.getOwnPropertyDescriptor(prototype, "byteLength")!.get!;
  const bufferOf = Object.getOwnPropertyDescriptor(prototype, "buffer")!.get!;
  const offsetOf = Object.getOwnPropertyDescriptor(prototype, "byteOffset")!.get!;
  return (view: ArrayBufferView): Uint8Array => {
    const length = lengthOf.call(view);
    // A typed array reports zero after transfer. Do not construct a view
    // over that detached buffer, even if its byte length would be zero.
    return length ? new Uint8Array(bufferOf.call(view), offsetOf.call(view), length) : new Uint8Array();
  };
}

export const typedBytes = viewReader(Object.getPrototypeOf(Uint8Array.prototype));
export const dataBytes = viewReader(DataView.prototype);

const bufferSize = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength")!.get!;
const sharedSize = typeof SharedArrayBuffer === "undefined" ? undefined :
  Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype, "byteLength")!.get!;

export function bufferBytes(input: ArrayBufferLike): Uint8Array {
  // The buffer can come from another realm, where instanceof would fail.
  let length: number;
  try {
    length = bufferSize.call(input);
  } catch (error) {
    if (!sharedSize || !(error instanceof TypeError)) throw error;
    length = sharedSize.call(input);
  }
  return length ? new Uint8Array(input, 0, length) : new Uint8Array();
}
