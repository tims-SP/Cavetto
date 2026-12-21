// Shared build-only validation: accept data, never execute getters or keep shared identity.
export function snapshotData(value, seen = new Set()) {
  if (value == null || ["number", "boolean", "string", "bigint"].includes(typeof value)) return value;
  if (typeof value !== "object" || seen.has(value)) throw new Error("Macro result must be a literal data value, without cycles or shared identity");
  seen.add(value);
  const array = Array.isArray(value);
  const keys = Reflect.ownKeys(value);
  if (array) {
    if (keys.length !== value.length + 1) throw new Error("Macro result must be a dense array without extra properties");
  } else {
    const proto = Object.getPrototypeOf(value);
    if (!proto || Object.getPrototypeOf(proto) !== null) throw new Error("Macro result must be a plain object");
  }
  const copy = array ? [] : {};
  for (const key of array ? Array.from({length: value.length}, (_, i) => String(i)) : keys) {
    const d = Object.getOwnPropertyDescriptor(value, key);
    if (typeof key !== "string" || !d || !d.enumerable || !("value" in d)) {
      throw new Error(array ? "Macro result must be a dense data array" : "Macro result must have enumerable string data properties");
    }
    Object.defineProperty(copy, key, {value: snapshotData(d.value, seen), enumerable: true});
  }
  return Object.freeze(copy);
}
