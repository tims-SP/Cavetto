// Spec: docs/specs/node-compat.md
// Pure URL conversions only. The file provider separately enforces sandbox scope.
import {Buffer} from "node:buffer";
import {posix, win32} from "node:path";
const {toUnicode}: typeof import("node:punycode") = require("punycode/");

type PathOptions = {windows?: boolean};
function invalid(code: string, message: string) { return Object.assign(new TypeError(message), {code}); }

export function domainToASCII(domain: string): string {
  if (!domain || /[/?#@]/.test(domain)) return "";
  try { return new URL("http://" + domain + "/").hostname; }
  catch (error) {
    if (error instanceof TypeError) return "";
    throw error;
  }
}
export function domainToUnicode(domain: string) { return toUnicode(domainToASCII(domain)); }

export function pathToFileURL(input: string, {windows = false}: PathOptions = {}) {
  if (typeof input !== "string") throw invalid("ERR_INVALID_ARG_TYPE", "Expected a string path");
  const path = windows ? win32 : posix;
  const resolved = path.resolve(input);
  const text = windows ? resolved.replaceAll("\\", "/") : resolved;
  const parts = text.split("/");
  const url = new URL("file:///");
  if (windows && text.startsWith("//")) {
    const host = parts[2];
    if (!host || !parts[3]) throw invalid("ERR_INVALID_ARG_VALUE", "Invalid UNC path");
    url.hostname = host;
    parts.splice(0, 3);
  }
  const encoded = parts.map(part => encodeURIComponent(part).replaceAll("%3A", ":").replaceAll("%40", "@")).join("/");
  const slash = input.endsWith("/") || input.endsWith(path.sep);
  url.pathname = slash && !encoded.endsWith("/") ? encoded + "/" : encoded;
  return url;
}

export function fileURLToPath(input: string | URL, {windows = false}: PathOptions = {}) {
  const url = typeof input === "string" ? new URL(input) : input;
  if (!(url instanceof URL)) throw invalid("ERR_INVALID_ARG_TYPE", "Expected URL");
  if (url.protocol !== "file:") throw invalid("ERR_INVALID_URL_SCHEME", "Expected a file URL");
  if (/%2f/i.test(url.pathname) || (windows && /%5c/i.test(url.pathname))) {
    throw invalid("ERR_INVALID_FILE_URL_PATH", "Encoded separator in file URL");
  }
  const path = decodeURIComponent(url.pathname);
  if (!windows) {
    if (url.hostname) throw invalid("ERR_INVALID_FILE_URL_HOST", "Expected a local file");
    return path;
  }
  const converted = path.replaceAll("/", "\\");
  if (url.hostname) return "\\\\" + domainToUnicode(url.hostname) + converted;
  if (!/^\/[A-Za-z]:\//.test(path)) throw invalid("ERR_INVALID_FILE_URL_PATH", "Expected absolute drive path");
  return converted.slice(1);
}

export function fileURLToPathBuffer(input: string | URL, options?: PathOptions) {
  return Buffer.from(fileURLToPath(input, options));
}

export function urlToHttpOptions(url: URL) {
  const {protocol, hostname, hash, search, pathname, href} = url;
  return Object.assign(Object.create(null), {
    protocol, hostname: hostname.replace(/^\[|\]$/g, ""), hash, search, pathname, path: pathname + search, href,
    ...(url.port && {port: Number(url.port)}),
    ...((url.username || url.password) && {
      auth: decodeURIComponent(url.username) + ":" + decodeURIComponent(url.password),
    }),
  });
}
