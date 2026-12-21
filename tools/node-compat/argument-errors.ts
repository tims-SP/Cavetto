// Spec: docs/specs/node-compat.md
import {inspect} from "node:util";

export function received(value: unknown) {
  if (value == null) return String(value);
  if (typeof value === "function") return "function " + value.name;
  if (typeof value === "object") {
    const name = value.constructor?.name;
    if (name) return "an instance of " + name;
    if (Object.getPrototypeOf(value) === null) {
      const hasFields = Reflect.ownKeys(value).some(key => Object.prototype.propertyIsEnumerable.call(value,key));
      return hasFields ? "[Object: null prototype]" : "[Object: null prototype] {}";
    }
    return inspect(value, {depth: -1});
  }
  const rendered = inspect(value, {colors: false});
  return "type " + typeof value + " (" + (rendered.length > 28 ? rendered.slice(0, 25) + "..." : rendered) + ")";
}
