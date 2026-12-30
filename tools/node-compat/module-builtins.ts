// Spec: docs/specs/node-compat.md
// The bootstrap receives only the names registered for this host. Do not
// consult require.cache, user hooks or a filesystem for builtin lookups.
declare const __CAVETTO_BUILTINS__: string[];
const names = new Set(__CAVETTO_BUILTINS__);
export const builtinModules = Object.freeze([...names]);

export function canonical(id: string): string | undefined {
  if (names.has(id)) return id;
  if (id.startsWith("node:")) {
    const name = id.slice(5);
    if (!name.startsWith("node:") && names.has(name)) return name;
  }
  return undefined;
}

export function isBuiltin(id: unknown): boolean {
  return typeof id === "string" && canonical(id) !== undefined;
}

export function getBuiltinModule(id: unknown): unknown {
  if (typeof id !== "string") {
    throw Object.assign(new TypeError("expected a module name"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  const key = canonical(id);
  const host = globalThis as typeof globalThis & {__cavettoNodeModules?: Record<string, unknown>};
  const modules = host.__cavettoNodeModules;
  return modules && key && Object.hasOwn(modules, key) ? modules[key] : undefined;
}
