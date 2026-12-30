// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
// The Board owns display order and capacity. The host retains the PNG bytes
// and checks that a mutation preserves every other copy before committing.
const LIMIT = 32;

function validId(value: unknown): value is string {
  return typeof value === "string" && /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(value);
}

export function boardImageIndex(message: unknown) {
  const invalid = { status: "invalid" };
  if (!message || typeof message !== "object" || Array.isArray(message)) return invalid;
  const fields = message as Record<string, unknown>;
  const { ids } = fields;
  if (!Object.hasOwn(fields, "ids") || !Array.isArray(ids) || ids.length > LIMIT ||
      !ids.every(validId) || new Set(ids).size !== ids.length) return invalid;
  const count = Object.keys(fields).length;
  if (count === 1) return { status: "ready", ids };
  if (count !== 2) return invalid;
  if (Object.hasOwn(fields, "append")) {
    const id = fields.append;
    if (!validId(id) || ids.includes(id)) return invalid;
    if (ids.length === LIMIT) return { status: "full" };
    return { status: "received", ids: [...ids, id].sort() };
  }
  const id = fields.remove;
  if (!Object.hasOwn(fields, "remove") || !validId(id) || !ids.includes(id)) return invalid;
  return { status: "removed", ids: ids.filter(other => other !== id) };
}
