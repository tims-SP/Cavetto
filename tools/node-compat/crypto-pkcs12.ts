// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {received} from "./argument-errors.ts";

type Handle = {id: number};
type Parsed = {key: Handle | null; certificate: string | null; others: string[]};
interface Provider {
  bytes(value: unknown): Uint8Array;
  sync(op: string, args: unknown[], bundle?: Uint8Array, password?: Uint8Array): unknown;
  adopt(descriptor: Handle): object;
  Certificate: new (bytes: Uint8Array) => object;
}

function binary(value: unknown) {
  return ArrayBuffer.isView(value) || value instanceof ArrayBuffer ||
    (typeof SharedArrayBuffer === "function" && value instanceof SharedArrayBuffer);
}

function invalid(message: string, code = "ERR_INVALID_ARG_TYPE"): never {
  throw Object.assign(new TypeError(message), {code});
}

export function pkcs12Provider({bytes, sync, adopt, Certificate}: Provider) {
  const certificate = (der: string) => new Certificate(Buffer.from(der, "base64"));
  return function parsePKCS12(bundle: unknown, options: unknown = {}) {
    if (!binary(bundle)) {
      invalid('The "bundle" argument must be an instance of ArrayBuffer, TypedArray, DataView, or Buffer. Received ' + received(bundle));
    }
    if (!options || typeof options !== "object" || Array.isArray(options)) {
      invalid('The "options" argument must be of type object. Received ' + received(options));
    }
    const {passphrase} = options as {passphrase?: unknown};
    if (passphrase !== undefined && typeof passphrase !== "string" && !binary(passphrase)) {
      invalid('The "options.passphrase" property must be of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView. Received ' + received(passphrase));
    }
    const password = passphrase === undefined ? undefined : bytes(passphrase);
    let parsed: Parsed;
    try {
      if (password?.includes(0)) {
        invalid("The property 'options.passphrase' must not contain null bytes.", "ERR_INVALID_ARG_VALUE");
      }
      parsed = sync("pkcs12.parse", [], bytes(bundle), password) as Parsed;
    } catch (error) {
      if (error instanceof Error && "code" in error && typeof error.code === "string") {
        const prefix = error.code + ": ";
        if (error.message.startsWith(prefix)) error.message = error.message.slice(prefix.length);
      }
      throw error;
    } finally {
      // Only the string conversion allocated an exclusively owned buffer.
      if (typeof passphrase === "string") password?.fill(0);
    }
    try {
      const leaf = parsed.certificate === null ? null : certificate(parsed.certificate);
      const additionalCertificates = parsed.others.map(certificate);
      const privateKey = parsed.key === null ? null : adopt(parsed.key);
      return {privateKey, certificate: leaf, additionalCertificates};
    } catch (error) {
      if (parsed.key) sync("key.drop", [parsed.key.id]);
      throw error;
    }
  };
}
