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
  const expanded = new Proxy(Object.create(null), {
    ownKeys() { return Reflect.ownKeys(options); },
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
      if (own(options, key)) return options[key];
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
  if (!result.tokens.some(token => token.kind === "option" &&
      token.value === undefined && token.name.startsWith("no-"))) {
    if (!tokens) delete result.tokens;
    return result;
  }
  const values = Object.create(null);
  for (const token of result.tokens) {
    if (token.kind !== "option") continue;
    let name = token.name;
    if (name === "__proto__") continue;
    let value = token.value ?? true;
    if (token.value === undefined && name.startsWith("no-")) {
      name = token.name = name.slice(3);
      value = false;
    }
    const option = get(options, name);
    if (option != null && get(option, "multiple")) (values[name] ??= []).push(value);
    else values[name] = value;
  }
  for (const [name, option] of Object.entries(options)) {
    if (name === "__proto__" || own(values, name)) continue;
    const fallback = get(option, "default");
    if (fallback !== undefined) values[name] = fallback;
  }
  result.values = values;
  if (!tokens) delete result.tokens;
  return result;
}

module.exports = {parseArgs};
