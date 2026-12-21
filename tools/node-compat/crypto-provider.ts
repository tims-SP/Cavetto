// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

// The Rust build has no FIPS provider or dynamically loadable OpenSSL engines.
// Match the public Node paths for a build without these optional capabilities.
export function installProviderControls(target: object, worker: boolean) {
  function getFips() { return 0; }
  function setFips(value: unknown) {
    if (worker) {
      throw Object.assign(new TypeError("Calling crypto.setFips() is not supported in workers"),
        {code: "ERR_WORKER_UNSUPPORTED_OPERATION"});
    }
    if (value) {
      throw Object.assign(new Error("Cannot set FIPS mode in a non-FIPS build."),
        {code: "ERR_CRYPTO_FIPS_UNAVAILABLE"});
    }
  }
  function setEngine(id: unknown, flags?: unknown) {
    if (typeof id !== "string") {
      throw Object.assign(new TypeError('The "id" argument must be of type string. Received ' + received(id)),
        {code: "ERR_INVALID_ARG_TYPE"});
    }
    if (flags && typeof flags !== "number") {
      throw Object.assign(new TypeError('The "flags" argument must be of type number. Received ' + received(flags)),
        {code: "ERR_INVALID_ARG_TYPE"});
    }
    throw Object.assign(new Error("Custom engines not supported by this OpenSSL"),
      {code: "ERR_CRYPTO_CUSTOM_ENGINE_NOT_SUPPORTED"});
  }

  let warned = false;
  function deprecate(method: string) {
    if (warned || process.noDeprecation) return;
    warned = true;
    process.emitWarning("The crypto.fips is deprecated. Please use crypto." + method + "()",
      "DeprecationWarning", "DEP0093");
  }
  Object.assign(target, {getFips, setFips, setEngine});
  Object.defineProperty(target, "fips", {
    get() { deprecate("getFips"); return getFips(); },
    set(value: unknown) { deprecate("setFips"); setFips(value); },
  });
}
