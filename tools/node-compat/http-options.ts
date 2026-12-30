// Spec: docs/specs/node-compat.md
type Options = Partial<Record<"headersTimeout" | "requestTimeout" | "keepAliveTimeout" | "keepAliveTimeoutBuffer" | "connectionsCheckingInterval", number>>;
function duration(value: number, name: string) {
  if (typeof value !== "number") {
    throw Object.assign(new TypeError(name + " must be a number"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (!Number.isSafeInteger(value) || value < 0) {
    throw Object.assign(new RangeError(name + " is out of range"), {code: "ERR_OUT_OF_RANGE"});
  }
  return value;
}
export function serverTimeouts(options: Options) {
  const {requestTimeout = 300000, keepAliveTimeout = 5000, connectionsCheckingInterval = 30000} = options;
  duration(requestTimeout, "requestTimeout");
  const {headersTimeout = Math.min(60000, requestTimeout)} = options;
  duration(headersTimeout, "headersTimeout");
  if (requestTimeout && headersTimeout > requestTimeout) {
    throw Object.assign(new RangeError("headersTimeout exceeds requestTimeout"), {code: "ERR_OUT_OF_RANGE"});
  }
  duration(keepAliveTimeout, "keepAliveTimeout");
  const {keepAliveTimeoutBuffer = 1000} = options;
  duration(keepAliveTimeoutBuffer, "keepAliveTimeoutBuffer");
  return {requestTimeout, headersTimeout, keepAliveTimeout,
    keepAliveTimeoutBuffer,
    connectionsCheckingInterval: duration(connectionsCheckingInterval, "connectionsCheckingInterval")};
}
