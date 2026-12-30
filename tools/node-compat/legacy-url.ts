// Spec: docs/specs/node-compat.md
import { received } from "./argument-errors.ts";

type ParseQuery = Record<string, unknown> | string | null;
type UrlLike = {
  protocol: string | null;
  slashes: boolean | null;
  auth: string | null;
  host: string | null;
  port: string | null;
  hostname: string | null;
  hash: string | null;
  search: string | null;
  query: ParseQuery;
  pathname: string | null;
  path: string | null;
  href: string | null;
  parse(url: unknown, parseQueryString?: boolean, slashesDenoteHost?: boolean): UrlLike;
  format(): string;
  resolve(relative: string): string;
  resolveObject(relative: UrlLike | string): UrlLike;
  parseHost(): void;
};

type UrlModule = {
  Url: { new (): UrlLike; prototype: UrlLike };
  parse(url: string | UrlLike, parseQueryString?: boolean, slashesDenoteHost?: boolean): UrlLike;
  format(obj: UrlLike | string): string;
  resolve(source: string, relative: string): string;
  resolveObject(source: string | null, relative: UrlLike | string): UrlLike | string | null;
};

type QueryString = {
  parse(str: string): Record<string, unknown>;
  stringify(obj: Record<string, unknown>): string;
};

const BAD_IDNA_CHARS = /[#%/:?@[\\\]^|]/;
function invalidUrl(input:string) {
  return Object.assign(new TypeError("Invalid URL"),{code:"ERR_INVALID_URL",input});
}

export function installLegacyUrl(mod: UrlModule, querystring: QueryString) {
  let warnedParse = false;
  let warnedPort = false;
  function warnParse() {
    if (warnedParse) return;
    const entry = process.argv[1] ?? "";
    if (/(^|[\\/])node_modules[\\/]/.test(entry)) return;
    warnedParse = true;
    process.emitWarning("\x60url.parse()\x60 behavior is not standardized and prone to errors that have security implications. Use the WHATWG URL API instead. CVEs are not issued for \x60url.parse()\x60 vulnerabilities.", "DeprecationWarning", "DEP0169");
  }
  const {format} = require("./url-format.ts");
  mod.format = format;
  const proto = mod.Url.prototype;
  proto.format = function() { return format(this); };
  const original = proto.parse;
  const resolveObject = proto.resolveObject;
  proto.parse = function parse(
    this: UrlLike,
    input: unknown,
    parseQueryString?: boolean,
    slashesDenoteHost?: boolean,
  ): UrlLike {
    if (typeof input !== "string") {
      throw Object.assign(new TypeError('The "url" argument must be of type string. Received '+received(input)),{code:"ERR_INVALID_ARG_TYPE"});
    }
    const url = input.replace(/^[\u0000-\u0020]+|[\u0000-\u0020]+$/g, "")
      .replace(/^[a-z][a-z0-9+.-]*:/i, protocol=>protocol.toLowerCase());
    const query = url.search(/[?#]/);
    let normalized = query < 0 ? url : url.slice(0, query) + url.slice(query).replaceAll("\\","%5C");
    const authority = /^(?:[a-z][a-z0-9+.-]*:)?\/\/([^/?#\\]*)/i.exec(normalized.trimStart())?.[1];
    if (authority?.includes("@") && normalized.startsWith("//")) slashesDenoteHost = true;
    if (authority && (!normalized.startsWith("//") || slashesDenoteHost)) {
      const cleaned = authority.replace(/[\t\r\n]/g,"");
      const index = normalized.indexOf("//")+2;
      normalized = normalized.slice(0,index) + cleaned + normalized.slice(index+authority.length);
      const host = cleaned.slice(cleaned.lastIndexOf("@")+1);
      const port = /^([^:]+|\[[^\]]+\]):(.*)$/.exec(host);
      if (port && !/^\d*$/.test(port[2] ?? "") && !warnedPort) {
        warnedPort = true;
        process.emitWarning("The URL "+url+" is invalid. Future versions of Node.js will throw an error.", "DeprecationWarning", "DEP0170");
      }
      // The browser package splits long labels and punctuation into the path.
      const longName = host.replace(/:\d*$/, "");
      if (/^[\w.!$&()*+,=-]+$/.test(longName) && (/[^\w.-]/.test(longName) || longName.split(".").some(part => part.length > 63))) {
        const start = normalized.indexOf("//") + 2 + cleaned.length - host.length;
        const result = original.call(this, normalized.slice(0,start)+"localhost"+normalized.slice(start+longName.length),false,slashesDenoteHost);
        result.hostname = longName.length > 255 ? "" : longName.toLowerCase();
        result.host = result.hostname + (result.port ? ":"+result.port : "");
        if (parseQueryString) result.query = querystring.parse(result.search?.slice(1) ?? "");
        result.href = result.format();
        return result;
      }
      if (host.includes("\0") && host.startsWith("[")) throw invalidUrl(url);
      for (const char of host) {
        if (char.charCodeAt(0) > 127 && BAD_IDNA_CHARS.test(char.normalize("NFKD"))) throw invalidUrl(url);
      }
      if (host && /^\u00ad+$/.test(host)) throw invalidUrl(url);
    }
    const result = original.call(this, normalized, false, slashesDenoteHost);
    if (parseQueryString) result.query = querystring.parse(result.search?.slice(1) ?? "");
    return result;
  };
  mod.parse = function(input, parseQueryString, slashesDenoteHost) {
    warnParse();
    if (input instanceof mod.Url) return input;
    return new mod.Url().parse(input, parseQueryString, slashesDenoteHost);
  };
  const resolve = mod.resolve;
  mod.resolve = function(source,relative) {
    warnParse();
    return resolve(source,relative);
  };
  const resolveFrom = mod.resolveObject;
  mod.resolveObject = function(source,relative) {
    warnParse();
    return resolveFrom(source,relative);
  };
  proto.resolveObject = function(relative) {
    const target = typeof relative === "string" ? mod.parse(relative, false, true) : relative;
    if (target.protocol === "file:" && target.slashes && this.protocol !== "file:") return target;
    // The resolver copies all relative fields for a protocol switch or
    // a network-path reference, including an explicitly empty auth.
    const replaced = target.protocol ? target.protocol !== this.protocol : target.slashes;
    const changed = (target.host != null && this.host !== target.host) ||
      (target.hostname != null && this.hostname !== target.hostname);
    const result = resolveObject.call(this,target);
    if (target.host != null && result.host === target.host) result.port = target.port;
    if (!replaced && changed && !target.auth) {
      result.auth = null;
      result.href = result.format();
    }
    return result;
  };
}
