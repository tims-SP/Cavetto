// Spec: docs/specs/node-compat.md
import {inspect} from "node:util";

export function received(value: unknown) {
  if (value == null) return String(value);
  if (typeof value === "string") {
    const text = value.length > 28 ? value.slice(0,25) + "..." : value;
    return "type string (" + (text.includes("'") ? JSON.stringify(text) : "'" + text + "'") + ")";
  }
  if (typeof value === "bigint") return `type bigint (${value}n)`;
  if (typeof value === "symbol") return `type symbol (${String(value)})`;
  if (typeof value === "function") return "function " + value.name;
  if (typeof value === "object") {
    const name = value.constructor?.name;
    if (typeof name === "string" && name !== "") return "an instance of " + name;
    if (Object.getPrototypeOf(value) === null && !(Symbol.for("nodejs.util.inspect.custom") in value)) {
      const hasFields = Reflect.ownKeys(value).some(key => Object.prototype.propertyIsEnumerable.call(value,key));
      return hasFields ? "[Object: null prototype]" : "[Object: null prototype] {}";
    }
    return inspect(value, {depth: -1});
  }
  const rendered = inspect(value, {colors: false});
  return "type " + typeof value + " (" + (rendered.length > 28 ? rendered.slice(0, 25) + "..." : rendered) + ")";
}
