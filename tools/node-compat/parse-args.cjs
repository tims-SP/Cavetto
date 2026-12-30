// Spec: docs/specs/node-compat.md
const {parseArgs: parseArgsBase} = require("@pkgjs/parseargs");
function parseArgs(config = {}) {
  const own = (object, key) => Object.prototype.hasOwnProperty.call(object, key);
  const get = (object, key) => own(object, key) ? object[key] : undefined;
  if (config == null) return parseArgsBase(config);
  const args = get(config, "args");
  const strict = get(config, "strict") ?? true;
  const allowPositionals = get(config, "allowPositionals") ?? !strict;
  const tokens = get(config, "tokens") ?? false;
  const allowNegative = get(config, "allowNegative") ?? false;
  const options = get(config, "options") ?? Object.create(null);
  const baseConfig = {args, strict, allowPositionals, tokens, options};
  if ((args != null && !Array.isArray(args)) || typeof strict !== "boolean" ||
      typeof allowPositionals !== "boolean" || typeof tokens !== "boolean") {
    return parseArgsBase(baseConfig);
  }
  if (typeof allowNegative !== "boolean") {
    throw require("./module-errors.ts").invalidType("allowNegative", "boolean", allowNegative);
  }
  if (!allowNegative || typeof options !== "object" || Array.isArray(options)) {
    return parseArgsBase(baseConfig);
  }
  // Expose synthetic negations only on lookup. Keep the provider's
  // validation order, original option receivers and short-flag selection.
  const negativeErrors = new Map();
  // The underlying parser ends with Object.entries(options). Retain that
  // enumeration so a default getter can even remove its own option.
  const entries = new Map();
  const expanded = new Proxy(Object.create(null), {
    ownKeys() { entries.clear(); return Reflect.ownKeys(options); },
    getOwnPropertyDescriptor(_, key) {
      const descriptor = Object.getOwnPropertyDescriptor(options, key);
      if (descriptor) return {configurable:true, enumerable:descriptor.enumerable};
      if (typeof key !== "string" || !key.startsWith("no-")) return;
      const name = key.slice(3);
      const option = get(options, name);
      if (option == null || get(option, "type") !== "boolean") return;
      if (strict) negativeErrors.set(`Option '--${key}' does not take an argument`, name);
      return {configurable:true, enumerable:false};
    },
    get(_, key) {
      if (own(options, key)) {
        const entry = options[key];
        entries.set(key, entry);
        return entry;
      }
      return {type:"boolean"};
    },
  });
  let result;
  try {
    result = parseArgsBase({args, strict, allowPositionals, options:expanded, tokens:true});
  } catch (error) {
    if (error != null && error.code === "ERR_PARSE_ARGS_INVALID_OPTION_VALUE" && negativeErrors.has(error.message)) {
      const name = negativeErrors.get(error.message);
      const short = get(options[name], "short");
      const shortAndLong = `${short ? `-${short}, ` : ''}--${name}`;
      error.message = `Option '${shortAndLong}' does not take an argument`;
    }
    throw error;
  }
  const affected = new Set();
  for (const token of result.tokens) {
    if (token.kind !== "option" || token.value !== undefined || !token.name.startsWith("no-")) continue;
    affected.add(token.name);
    affected.add(token.name.slice(3));
  }
  if (affected.size === 0) {
    if (!tokens) delete result.tokens;
    return result;
  }
  const values = Object.create(null);
  for (const token of result.tokens) {
    if (token.kind !== "option") continue;
    let name = token.name;
    if (name === "__proto__") continue;
    if (!affected.has(name)) {
      if (own(result.values, name)) values[name] = result.values[name];
      continue;
    }
    let value = token.value ?? true;
    if (token.value === undefined && name.startsWith("no-")) {
      name = token.name = name.slice(3);
      value = false;
    }
    const option = get(options, name);
    if (option != null && get(option, "multiple")) {
      if (values[name]) Array.prototype.push.call(values[name], value);
      else values[name] = [value];
    } else values[name] = value;
  }
  for (const [name, entry] of entries) {
    if (name === "__proto__" || own(values, name)) continue;
    if (!affected.has(name)) {
      if (own(result.values, name)) values[name] = result.values[name];
      continue;
    }
    const fallback = entry == null ? undefined : get(entry, "default");
    if (fallback !== undefined) values[name] = fallback;
  }
  result.values = values;
  if (!tokens) delete result.tokens;
  return result;
}

module.exports = {parseArgs};
