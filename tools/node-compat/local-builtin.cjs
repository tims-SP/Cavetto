// Spec: docs/specs/node-compat.md
// These providers include private protocol helpers. Expose exactly the
// local API selected at build time in both Web applications and Workers.
module.exports = function localBuiltin(id, keys, source) {
  return Object.fromEntries(keys.map(key => {
    if (!Object.hasOwn(source,key)) throw new Error("Missing local builtin export " + id + "." + key);
    return [key,source[key]];
  }));
};
