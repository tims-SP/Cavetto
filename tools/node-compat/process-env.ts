// Spec: docs/specs/node-compat.md
// A realm-local environment. The underlying host environment is never changed.
export function environment(values: Record<string,string>) {
  const env = Object.fromEntries(Object.entries(values));
  function set(key: PropertyKey, value: unknown) {
    if (typeof key === "symbol" || typeof value === "symbol")
      throw new TypeError("Cannot convert a Symbol value to a string");
    const name = String(key).split("\0",1)[0]!;
    const text = String(value).split("\0",1)[0]!;
    if (name && !name.includes("=")) {
      Object.defineProperty(env,name,{value:text,writable:true,enumerable:true,configurable:true});
    }
    return true;
  }
  const lookup = (name: string|symbol) => typeof name === "string" ? name.split("\0",1)[0]! : name;
  return new Proxy(env,{
    set: (_,key,value) => set(key,value),
    get: (target,key) => Reflect.get(target,lookup(key)),
    has: (target,key) => Reflect.has(target,lookup(key)),
    deleteProperty: (target,key) => Reflect.deleteProperty(target,lookup(key)),
    defineProperty(_,key,descriptor) {
      if (!Object.hasOwn(descriptor,"value") || !descriptor.configurable || !descriptor.writable || !descriptor.enumerable) {
        const accessor = Object.hasOwn(descriptor,"get") || Object.hasOwn(descriptor,"set");
        const message = accessor ? "'process.env' does not accept an accessor(getter/setter) descriptor" :
          "'process.env' only accepts a configurable, writable, and enumerable data descriptor";
        throw Object.assign(new TypeError(message),{code:"ERR_INVALID_OBJECT_DEFINE_PROPERTY"});
      }
      return set(key,descriptor.value);
    },
  });
}
