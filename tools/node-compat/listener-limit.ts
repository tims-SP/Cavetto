// Spec: docs/specs/node-compat.md
export function validateMaxListeners(count: unknown, name = "setMaxListeners") {
  if (typeof count !== "number") {
    const {received} = require("./argument-errors.ts");
    throw Object.assign(new TypeError(
      `The "${name}" argument must be of type number. Received ${received(count)}`),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (!(count >= 0)) {
    throw Object.assign(new RangeError(
      `The value of "${name}" is out of range. It must be >= 0. Received ${String(count)}`),
      {code: "ERR_OUT_OF_RANGE"});
  }
}
