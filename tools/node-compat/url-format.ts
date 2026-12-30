// Spec: docs/specs/node-compat.md
import {domainToUnicode} from "./url-helpers.ts";
import { received } from "./argument-errors.ts";

type UrlObject = {
  protocol?: string | null;
  slashes?: boolean | null;
  auth?: string | null;
  host?: string | null;
  hostname?: string | null;
  port?: string | number | null;
  pathname?: string | null;
  search?: string | null;
  query?: string | Record<string, unknown> | null;
  hash?: string | null;
};

const slashedProtocol = new Set(['http:', 'https:', 'ftp:', 'gopher:', 'file:', 'ws:', 'wss:']);

function encodeAuthPart(value: string): string {
  return encodeURIComponent(value).replace(/%3A/gi, ':');
}

function getSearch(obj: UrlObject): string {
  // Legacy format serializes the query first, even when search overrides it.
  const query = obj.query !== null && typeof obj.query === "object"
    ? require("./querystring.cjs").stringify(obj.query)
    : "";
  const explicit = obj.search;
  const search = typeof explicit === "string" && explicit ? explicit : query;
  if (!search) return "";
  return search[0] === "?" ? search : "?" + search;
}

function formatFromObject(obj: UrlObject): string {
  const rawAuth = obj.auth;
  const auth = typeof rawAuth === "string" && rawAuth ? encodeAuthPart(rawAuth) + "@" : "";
  let protocol = obj.protocol ?? '';
  if (protocol && protocol[protocol.length - 1] !== ':') protocol += ':';
  const pathname = obj.pathname ?? '';
  const rawHash = obj.hash;
  let host = "";
  // An explicit authority wins without consulting hostname or port getters.
  if (obj.host) {
    host = auth + obj.host;
  } else if (obj.hostname) {
    const name = obj.hostname;
    const ipv6 = name.includes(":") && !(name.startsWith("[") && name.endsWith("]"));
    host = auth + (ipv6 ? "[" + name + "]" : name);
    if (obj.port) host += ":" + obj.port;
  }

  const search = getSearch(obj);
  const hash = typeof rawHash === "string" && rawHash
    ? (rawHash.startsWith("#") ? rawHash : "#" + rawHash) : "";
  const slashes = obj.slashes || (host && slashedProtocol.has(protocol));
  const prefix = slashes && pathname && !pathname.startsWith("/") ? "/" : "";
  const path = pathname.replaceAll("?","%3F").replaceAll("#","%23");
  const authority = slashes || protocol === "file:" ? "//" + host : host;
  return protocol + authority + prefix + path + search.replaceAll("#","%23") + hash;
}

function formatURL(input: URL, options?: { auth?: unknown; fragment?: unknown; search?: unknown; unicode?: unknown }): string {
  const fragment = options?.fragment == null || Boolean(options.fragment);
  const unicode = options?.unicode != null && Boolean(options.unicode);
  const search = options?.search == null || Boolean(options.search);
  const auth = options?.auth == null || Boolean(options.auth);
  const u = new URL(input.href);
  if (!auth) {
    u.username = '';
    u.password = '';
  }
  if (!fragment) u.hash = '';
  if (!search) u.search = '';

  if (!unicode || !u.hostname) return u.href;
  const authority = u.protocol.length + 2;
  const hasAuth = u.username || u.password;
  const offset = hasAuth ? u.href.indexOf("@", authority) + 1 : authority;
  const hostname = domainToUnicode(u.hostname) || u.hostname;
  return u.href.slice(0,offset) + hostname + u.href.slice(offset + u.hostname.length);
}

function invalid(name: string, type: string, value: unknown): never {
  throw Object.assign(new TypeError('The "' + name + '" argument must be of type ' + type + '. Received ' + received(value)), {code: 'ERR_INVALID_ARG_TYPE'});
}

export function format(input: unknown, options?: unknown): string {
  if (typeof input === 'string') return require('url').parse(input).format();
  if (input instanceof URL) {
    if (options && (typeof options !== "object" || Array.isArray(options))) invalid("options","object",options);
    return formatURL(input, options || undefined);
  }
  if (!input || typeof input !== "object") invalid("urlObject", "string or an instance of URL", input);
  return formatFromObject(input);
}
