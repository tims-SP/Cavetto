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
  if (typeof obj.search === 'string' && obj.search) {
    return obj.search[0] === '?' ? obj.search : `?${obj.search}`;
  }
  if (obj.query && typeof obj.query === "object") {
    const text = require("./querystring.cjs").stringify(obj.query);
    if (text) return "?" + text;
  }
  return "";
}

function formatFromObject(obj: UrlObject): string {
  let protocol = obj.protocol ?? '';
  if (protocol && protocol[protocol.length - 1] !== ':') protocol += ':';

  let hostname = obj.hostname ?? '';
  if (hostname.includes(':') && !(hostname.startsWith('[') && hostname.endsWith(']'))) hostname = '[' + hostname + ']';
  const port = obj.port != null && obj.port !== '' ? `:${obj.port}` : '';
  const host = obj.host || `${hostname}${port}`;

  const pathname = obj.pathname ?? '';
  const search = getSearch(obj);
  const hash = typeof obj.hash === 'string' && obj.hash
    ? (obj.hash[0] === '#' ? obj.hash : `#${obj.hash}`)
    : '';

  const auth = typeof obj.auth === 'string' && obj.auth
    ? `${encodeAuthPart(obj.auth)}@`
    : '';

  const slashes = obj.slashes || protocol === "file:" || (host && (!protocol || slashedProtocol.has(protocol)));
  const prefix = slashes && pathname && !pathname.startsWith("/") ? "/" : "";
  const path = pathname.replaceAll("?","%3F").replaceAll("#","%23");
  return protocol + (slashes ? "//" : "") + (host ? auth + host : "") + prefix + path + search.replaceAll("#","%23") + hash;
}

function formatURL(input: URL, options: { auth?: unknown; fragment?: unknown; search?: unknown; unicode?: unknown }): string {
  const u = new URL(input.href);
  if (options.auth !== undefined && !options.auth) {
    u.username = '';
    u.password = '';
  }
  if (options.fragment !== undefined && !options.fragment) u.hash = '';
  if (options.search !== undefined && !options.search) u.search = '';

  if (!options.unicode || !u.hostname) return u.href;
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
    if (options != null && typeof options !== "object") invalid("options","object",options);
    return formatURL(input, options ?? {});
  }
  if (!input || typeof input !== "object") invalid("urlObject", "string or an instance of URL", input);
  return formatFromObject(input);
}
