// Spec: docs/specs/node-compat.md
const {toUnicode}: typeof import("node:punycode") = require("punycode/");

function invalid(code: string, message: string): TypeError {
  return Object.assign(new TypeError(message), {code});
}

// TLS identity checks continue to require a strict WHATWG hostname.
export function strictHostname(text: string): string {
  if (!text || /[/?#@]/.test(text)) return "";
  try {
    return new URL("http://" + text + "/").hostname;
  } catch (error) {
    if (error instanceof TypeError) return "";
    throw error;
  }
}

function normalizeDomain(value: unknown, count: number): string {
  if (count === 0) {
    throw invalid("ERR_MISSING_ARGS", 'The "domain" argument must be specified');
  }
  let text = `${value}`;
  text = text.replace(/[\t\n\r]/g, "");
  const end = text.search(/[/?#\\]/);
  if (end !== -1) text = text.slice(0, end);
  if (text === "" || text.includes("@")) return "";

  // URL parsing discards default ports, but domain conversion rejects every port.
  if (text.includes(":") && !(text.startsWith("[") && text.endsWith("]"))) return "";
  const strict = strictHostname(text);
  if (strict !== "") return strict;

  // Node preserves ASCII ACE labels which fail IDNA conversion. Check
  // the rest of the hostname separately, including numeric final labels.
  if (text.includes("%")) {
    try {
      text = decodeURIComponent(text);
    } catch {
      return "";
    }
  }
  if (/[^\x00-\x7f]/.test(text)) return "";
  for (const ch of text) {
    const code = ch.charCodeAt(0);
    if (code <= 0x20 || code === 0x7f ||
        "#%/ :<>?@[\\]^|".includes(ch)) {
      return "";
    }
  }
  if (!/(^|\.)xn--/i.test(text)) return "";

  text = text.toLowerCase();
  const masked = text.replace(/(^|[.])xn--/g, "$1zz--");
  return strictHostname(masked) === masked ? text : "";
}

function toUnicodeDomain(text: string): string {
  const labels = text.split(".");
  const out: string[] = [];
  for (const label of labels) {
    if (!/^xn--/i.test(label)) {
      out.push(label);
      continue;
    }
    if (strictHostname(label) === "") {
      out.push(label);
      continue;
    }
    try {
      out.push(toUnicode(label));
    } catch {
      out.push(label);
    }
  }
  return out.join(".");
}

export function domainToASCII(domain: string): string {
  return normalizeDomain(domain, arguments.length);
}

export function domainToUnicode(domain: string): string {
  const normalized = normalizeDomain(domain, arguments.length);
  return normalized === "" ? "" : toUnicodeDomain(normalized);
}
