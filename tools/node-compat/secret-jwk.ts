// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";

type Algorithm = {name: string; hash?: {name: string}};
function reject(message: string): never {
  if (typeof DOMException === "function") throw new DOMException(message, "DataError");
  throw Object.assign(new Error(message), {name: "DataError"});
}
function identifier(algorithm: Algorithm, length: number) {
  if (algorithm.name.toUpperCase() === "CHACHA20-POLY1305") return "C20P";
  if (algorithm.name === "KMAC128" || algorithm.name === "KMAC256") return "K" + algorithm.name.slice(4);
  if (algorithm.name === "HMAC") {
    const hash = algorithm.hash?.name;
    return hash === "SHA-1" ? "HS1" : "HS" + hash?.slice(4);
  }
  return "A" + (length * 8) + algorithm.name.slice(4);
}
export function readSecret(jwk: JsonWebKey, algorithm: Algorithm, extractable: boolean, usages: string[]) {
  if (!jwk || !jwk.kty || typeof jwk.k !== "string" || !/^[A-Za-z0-9_-]+$/.test(jwk.k)) reject("Invalid keyData");
  if (jwk.kty !== "oct") reject('Invalid JWK "kty" Parameter');
  const bytes = Buffer.from(jwk.k, "base64url");
  if (bytes.toString("base64url") !== jwk.k) reject("Invalid key encoding");
  if (jwk.ext === false && extractable) reject('JWK "ext" Parameter and extractable mismatch');
  if (jwk.use !== undefined && jwk.use !== (["HMAC","KMAC128","KMAC256"].includes(algorithm.name) ? "sig" : "enc")) reject('Invalid JWK "use" Parameter');
  if (jwk.alg !== undefined && jwk.alg !== identifier(algorithm, bytes.length)) reject('JWK "alg" does not match the requested algorithm');
  const ops = jwk.key_ops;
  if (ops !== undefined) {
    if (!Array.isArray(ops) || ops.some(op => typeof op !== "string")) reject("Invalid key operations");
    // Unknown operation names are allowed for forward compatibility but still must be unique.
    const allowed = new Set(ops);
    if (allowed.size !== ops.length || usages.some(op => !allowed.has(op))) reject("Key operations and usage mismatch");
  }
  return bytes;
}
export function writeSecret(bytes: Buffer, algorithm: Algorithm, usages: string[]) {
  return {kty: "oct", k: bytes.toString("base64url"), alg: identifier(algorithm, bytes.length),
    key_ops: [...usages], ext: true};
}
