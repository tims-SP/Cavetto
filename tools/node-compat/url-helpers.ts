// Spec: docs/specs/node-compat.md
// Pure URL conversions only. The file provider separately enforces sandbox scope.
import {Buffer} from "node:buffer";
import {posix, win32} from "node:path";
import {received} from "./argument-errors.ts";
import {domainToUnicode} from "./url-domain.ts";
export {domainToASCII, domainToUnicode} from "./url-domain.ts";

type PathOptions = {windows?: boolean};

function invalid(code: string, message: string): TypeError {
  return Object.assign(new TypeError(message), {code});
}

function fileUrlPathInvalid(url: URL, message: string): TypeError {
  return Object.assign(new TypeError(message), {
    code: "ERR_INVALID_FILE_URL_PATH",
    input: url,
  });
}

function validatePathInput(input: unknown): asserts input is string {
  if (typeof input !== "string") {
    throw invalid("ERR_INVALID_ARG_TYPE", `The "path" argument must be of type string. Received ${received(input)}`);
  }
}

function encodeFileUrlPath(text: string): string {
  let out = "";
  for (const ch of text) {
    const code = ch.codePointAt(0)!;
    if (code > 0x7e || code <= 0x20 || "[]|~".includes(ch) || ch === "%" || ch === "#" || ch === "?" || ch === "\\" || ch === "^" ||
        ch === "`" || ch === "{" || ch === "}" || ch === "<" || ch === ">" || ch === '"') {
      for (const byte of Buffer.from(ch, "utf8")) {
        out += "%" + byte.toString(16).toUpperCase().padStart(2, "0");
      }
    } else {
      out += ch;
    }
  }
  return out;
}

export function pathToFileURL(input: string, options?: PathOptions | null): URL {
  validatePathInput(input);
  const windows = Boolean(options?.windows);
  const pathImpl = windows ? win32 : posix;

  if (windows) {
    if (input.startsWith("\\\\?\\UNC\\")) {
      input = "\\\\" + input.slice("\\\\?\\UNC\\".length);
    } else if (input.startsWith("\\\\?\\")) {
      input = input.slice(4);
    }
  }

  let url = new URL("file:///");
  let path: string;
  if (windows && input.startsWith("\\\\")) {
    const end = input.indexOf("\\", 2);
    if (end <= 2) throw invalid("ERR_INVALID_ARG_VALUE", "Invalid UNC path");
    const host = input.slice(2,end).split(/[/?#]/)[0];
    try { url = new URL("file://" + host + "/"); }
    catch { throw invalid("ERR_INVALID_URL", "Invalid URL"); }
    path = win32.normalize(input.slice(end)).replaceAll("\\","/");
  } else {
    path = pathImpl.resolve(input);
    if (windows) path = path.replaceAll("\\","/");
  }
  if (!path.endsWith("/") && (input.endsWith("/") || input.endsWith(pathImpl.sep))) path += "/";
  url.pathname = encodeFileUrlPath(path);
  return url;
}

function decodeFilePathBuffer(path: string): Buffer {
  const {unescapeBuffer} = require("./querystring.cjs");
  return unescapeBuffer(Buffer.from(path).toString("latin1"), false);
}

function filePath(input: string | URL, windows: boolean, bytes: false): string;
function filePath(input: string | URL, windows: boolean, bytes: true): Buffer;
function filePath(input: string | URL, windows: boolean, bytes: boolean): string | Buffer {
  const url = typeof input === "string" ? new URL(input) : input;
  if (!url || typeof url !== "object" || !("href" in url) || !("protocol" in url) || "auth" in url) throw invalid("ERR_INVALID_ARG_TYPE", `The "path" argument must be of type string or an instance of URL. Received ${received(input)}`);
  if (url.protocol !== "file:") throw invalid("ERR_INVALID_URL_SCHEME", "The URL must be of scheme file");
  if (!windows && url.hostname !== "") throw invalid("ERR_INVALID_FILE_URL_HOST", "File URL host must be localhost or empty");
  const pathname = url.pathname;
  if (typeof pathname !== "string") throw new TypeError("Expected a URL pathname");
  if (!bytes && (/%2f/i.test(pathname) || (windows && /%5c/i.test(pathname)))) {
    throw fileUrlPathInvalid(url, windows ? "File URL path must not include encoded \\\\ or / characters" : "File URL path must not include encoded / characters");
  }
  const path = bytes ? pathname : decodeURIComponent(pathname);
  if (!windows) return bytes ? decodeFilePathBuffer(path) : path;
  const converted = path.replaceAll("/", "\\");
  if (url.hostname) {
    const unc = "\\\\" + domainToUnicode(url.hostname) + converted;
    return bytes ? decodeFilePathBuffer(unc) : unc;
  }
  if (bytes) {
    const decoded = decodeFilePathBuffer(converted);
    const drive = decoded[1];
    if (drive === undefined || !((drive >= 0x41 && drive <= 0x5a) || (drive >= 0x61 && drive <= 0x7a)) || decoded[2] !== 0x3a) {
      throw fileUrlPathInvalid(url, "File URL path must be absolute");
    }
    return decoded.subarray(1);
  }
  if (!/^\/[A-Za-z]:/.test(path)) throw fileUrlPathInvalid(url, "File URL path must be absolute");
  return converted.slice(1);
}

export function fileURLToPath(input: string | URL, options?: PathOptions | null): string {
  return filePath(input, Boolean(options?.windows), false);
}

export function fileURLToPathBuffer(input: string | URL, options?: PathOptions | null): Buffer {
  return filePath(input, Boolean(options?.windows), true);
}

export function urlToHttpOptions(url: URL): Record<string, unknown> {
  if ((typeof url !== "object" && typeof url !== "function") || url === null) {
    throw invalid("ERR_INVALID_ARG_TYPE", `The "url" argument must be of type object. Received ${received(url)}`);
  }
  // Read these fields before copying own properties. Accessors can observe the order.
  const hostname = url.hostname;
  const pathname = url.pathname;
  const port = url.port;
  const username = url.username;
  const password = url.password;
  const search = url.search;
  const options: Record<string, unknown> = {
    __proto__: null,
    ...url,
  };
  options.protocol = url.protocol;
  options.hostname = hostname && hostname[0] === "[" ? String.prototype.slice.call(hostname, 1, -1) : hostname;
  options.hash = url.hash;
  options.search = search;
  options.pathname = pathname;
  options.path = `${pathname || ""}${search || ""}`;
  options.href = url.href;
  if (port !== "") {
    options.port = Number(port);
  }
  if (username || password) {
    options.auth = decodeURIComponent(username) + ":" + decodeURIComponent(password);
  }
  return options;
}
