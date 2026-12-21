// Spec: docs/specs/node-compat.md
const weakSetAdd = WeakSet.prototype.add;
const weakSetHas = WeakSet.prototype.has;
const namespaces = new WeakSet<object>();

export function markNamespace(obj: object): void {
  weakSetAdd.call(namespaces, obj);
}

export function isModuleNamespaceObject(value: unknown): boolean {
  return value !== null && typeof value === "object" && weakSetHas.call(namespaces, value);
}
