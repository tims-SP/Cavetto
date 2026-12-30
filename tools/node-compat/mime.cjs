// Spec: docs/specs/node-compat.md
// Keep the WHATWG parser and serializer, exposing Node's live parameter view.
const Mime = require("whatwg-mimetype");
const backing = new WeakMap();
const parsed = Symbol("parsed MIME");
const invalidToken = /[^!#$%&'*+.^_\x60|~A-Za-z0-9-]/;
const invalidQuoted = /[^\t\x20-\x7e\x80-\xff]/;

function codedTypeError(code, message) {
  const error = Object.assign(new TypeError(message), {code});
  Object.defineProperty(error, "toString", {
    value() { return this.name + " [" + this.code + "]: " + this.message; },
    configurable: true, writable: true,
  });
  return error;
}

function syntax(production, text, index) {
  const suffix = index === -1 ? "" : " at " + index;
  throw codedTypeError("ERR_INVALID_MIME_SYNTAX",
    'The MIME syntax for a ' + production + ' in "' + text + '" is invalid' + suffix);
}

function checkToken(production, text) {
  const index = text.search(invalidToken);
  if (!text || index !== -1) syntax(production, text, index);
}

// Only diagnose rejected input. Offsets are relative to the failed production,
// while the error retains the original input including leading whitespace.
function invalidEssence(text) {
  const value = text.replace(/^[\t\n\r ]+/, "");
  const slash = value.indexOf("/");
  const type = slash === -1 ? value : value.slice(0, slash);
  const index = type.search(invalidToken);
  if (slash <= 0 || index !== -1) syntax("type", text, index);
  const subtype = value.slice(slash + 1).split(";", 1)[0].replace(/[\t\n\r ]+$/, "");
  syntax("subtype", text, subtype.search(invalidToken));
}

class MIMEParams {
  constructor() { backing.set(this, new Mime("text/plain")); }
  get(key) { return backing.get(this).parameters.get(`${key}`) ?? null; }
  has(key) { return backing.get(this).parameters.has(`${key}`); }
  delete(key) { backing.get(this).parameters.delete(`${key}`); }
  set(key, value) {
    const parameters = backing.get(this).parameters;
    const name = `${key}`.replace(/[A-Z]/g, c => c.toLowerCase());
    const text = `${value}`;
    checkToken("parameter name", name);
    const index = text.search(invalidQuoted);
    if (index !== -1) syntax("parameter value", text, index);
    parameters.set(name, text);
  }
  *entries() { yield* backing.get(this).parameters.entries(); }
  *keys() { yield* backing.get(this).parameters.keys(); }
  *values() { yield* backing.get(this).parameters.values(); }
  toString() {
    const mime = backing.get(this);
    return mime.toString().slice(mime.essence.length + 1);
  }
}

class MIMEType {
  #mime;
  #params;
  constructor(input, token = null) {
    if (token === parsed) {
      this.#mime = input;
    } else {
      const text = `${input}`;
      if (token != null) {
        throw codedTypeError("ERR_ILLEGAL_CONSTRUCTOR", "Illegal constructor");
      }
      this.#mime = Mime.parse(text);
      if (!this.#mime) invalidEssence(text);
    }
    this.#params = new MIMEParams();
    backing.set(this.#params, this.#mime);
  }
  static parse(input) {
    const mime = Mime.parse(`${input}`);
    return mime ? new MIMEType(mime, parsed) : null;
  }
  get type() { return this.#mime.type; }
  set type(value) {
    const text = `${value}`;
    checkToken("type", text);
    this.#mime.type = text;
  }
  get subtype() { return this.#mime.subtype; }
  set subtype(value) {
    const text = `${value}`;
    checkToken("subtype", text);
    this.#mime.subtype = text;
  }
  get essence() { return this.#mime.essence; }
  get params() { return this.#params; }
  toString() { return this.#mime.toString(); }
}

for (const proto of [MIMEType.prototype, MIMEParams.prototype]) {
  Object.defineProperty(proto, "toJSON", {value: proto.toString, configurable: true, writable: true});
}
Object.defineProperty(MIMEParams.prototype, Symbol.iterator, {
  value: MIMEParams.prototype.entries, configurable: true, writable: true,
});
module.exports = {MIMEType, MIMEParams};
