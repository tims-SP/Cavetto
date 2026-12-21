// Spec: docs/specs/node-compat.md
// Cavetto applications are bundles, not Node single-executable applications.
import {received} from "./argument-errors.ts";

export function isSea() { return false; }

function validate(name: string, value: unknown) {
  if (typeof value !== "string") {
    throw Object.assign(new TypeError(`The "${name}" argument must be of type string. Received ${received(value)}`),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
}

function unavailable(): never {
  throw Object.assign(new Error("Operation cannot be invoked when not in a single-executable application"),
    {code: "ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION"});
}

export function getAssetKeys() { return unavailable(); }
export function getRawAsset(key: string) { validate("key", key); return unavailable(); }
export function getAssetAsBlob(key: string, _options?: BlobPropertyBag) { validate("key", key); return unavailable(); }
export function getAsset(key: string, encoding?: string) {
  validate("key", key);
  if (encoding !== undefined) validate("encoding", encoding);
  return unavailable();
}
