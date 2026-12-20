// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

const MAX_LENGTH = 4294967295;

export function validateLength(length: unknown): number {
  if (typeof length !== "number") {
    throw Object.assign(
      new TypeError('The "length" argument must be of type number. Received ' + received(length)),
      {code: "ERR_INVALID_ARG_TYPE"},
    );
  }
  if (!Number.isInteger(length) || length < 1 || length > MAX_LENGTH) {
    const expected = Number.isInteger(length)
      ? ">= 1 && <= 4294967295"
      : "an integer";
    throw Object.assign(
      new RangeError(
        'The value of "length" is out of range. It must be ' + expected + ". Received " + length,
      ),
      {code: "ERR_OUT_OF_RANGE"},
    );
  }
  return length;
}

export function validateLabel(label: unknown): string {
  if (typeof label !== "string") {
    throw Object.assign(
      new TypeError('The "label" argument must be of type string. Received ' + received(label)),
      {code: "ERR_INVALID_ARG_TYPE"},
    );
  }
  return label;
}

export function validateContext(context: unknown): Buffer | null {
  if (context === undefined) return null;
  if (!ArrayBuffer.isView(context)) {
    throw Object.assign(
      new TypeError(
        'The "context" argument must be an instance of Buffer, TypedArray, or DataView. Received ' +
          received(context),
      ),
      {code: "ERR_INVALID_ARG_TYPE"},
    );
  }
  return Buffer.from(context.buffer, context.byteOffset, context.byteLength);
}

export function validateEstablished(tlsInfo: unknown, id: unknown): void {
  if (tlsInfo != null && id == null) {
    // Node retains the handshake state but clears its handle after close.
    throw new TypeError("Cannot read properties of null (reading 'exportKeyingMaterial')");
  }
  if (tlsInfo === undefined || tlsInfo === null || id === null || id === undefined) {
    throw Object.assign(new Error("TLS socket connection must be securely established"), {
      code: "ERR_TLS_INVALID_STATE",
    });
  }
}
