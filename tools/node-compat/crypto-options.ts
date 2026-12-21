// Spec: docs/specs/node-compat.md
// The legacy crypto constructors support both Foo(...) and new Foo(...).
export function callable<T extends new (...args: never[]) => object>(ctor: T) {
  return new Proxy(ctor, {apply: (target, _receiver, args) => Reflect.construct(target, args)});
}

interface CipherOptions {
  authTagLength?: number;
  ctsMode?: string;
  xtsStandard?: string;
}
function invalid(name: string, type = false): never {
  throw Object.assign(new TypeError("Invalid cipher option " + name), {
    code: type ? "ERR_INVALID_ARG_TYPE" : "ERR_INVALID_ARG_VALUE",
  });
}

// Read each option only once. Unsupported modes must never silently fall back.
export function validateOptions(options: CipherOptions | null | undefined, aead: boolean, gcm: boolean) {
  const tag = options?.authTagLength;
  if (tag != null && (!Number.isInteger(tag) || tag < 0 || tag > 0xffffffff)) invalid("authTagLength");
  const cts = options?.ctsMode;
  if (cts != null && typeof cts !== "string") invalid("ctsMode", true);
  const xts = options?.xtsStandard;
  if (xts != null && typeof xts !== "string") invalid("xtsStandard", true);
  if (cts != null && !["CS1", "CS2", "CS3"].includes(cts)) invalid("ctsMode");
  if (xts != null && !["GB", "IEEE"].includes(xts)) invalid("xtsStandard");
  if (cts != null || xts != null) {
    throw Object.assign(new Error("CTS and XTS modes unavailable"), {code: "ERR_CRYPTO_UNSUPPORTED_OPERATION"});
  }
  if (tag != null && (!aead || tag > 16 || tag < (gcm ? 12 : 16))) {
    throw Object.assign(new TypeError("Unsupported authentication tag length"), {code: "ERR_CRYPTO_INVALID_AUTH_TAG"});
  }
  return tag;
}
