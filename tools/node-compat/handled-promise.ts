// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

const host = globalThis as typeof globalThis & {
  __cavettoMarkPromise?: (promise: unknown) => boolean;
};
const mark = host.__cavettoMarkPromise;
delete host.__cavettoMarkPromise;

export function markPromiseAsHandled(promise: unknown): void {
  if (!mark) throw new Error("Missing native Promise rejection tracker");
  if (!mark(promise)) {
    const message = 'The "promise" argument must be an instance of Promise. Received ' + received(promise);
    throw Object.assign(new TypeError(message), {code: "ERR_INVALID_ARG_TYPE"});
  }
}
