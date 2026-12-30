// Spec: docs/specs/node-compat.md
// Resolve package maps before touching the selected application file.
import {moduleError} from "./module-errors.ts";

export const commonJSConditions = Object.freeze(["require", "node", "node-addons", "module-sync"]);

interface Match {
  key: string;
  value: unknown;
  capture?: string;
  importer: string | undefined;
}

function invalidConfig(manifest: string, detail: string): never {
  throw moduleError("ERR_INVALID_PACKAGE_CONFIG", "Invalid package config " + manifest + ". " + detail);
}

export function invalidTarget(manifest: string, key: string, value: unknown, importer?: string): never {
  const target = JSON.stringify(value);
  const what = key === "." ? 'main target ' + target + " defined" : "target " + target + " defined for '" + key + "'";
  const field = importer ? "imports" : "exports";
  throw moduleError("ERR_INVALID_PACKAGE_TARGET", 'Invalid "' + field + '" ' + what +
    " in the package config " + manifest + (importer ? " imported from " + importer : ""));
}

function matchPackage(map: unknown, subpath: string, manifest: string, importer?: string): Match | undefined {
  if (map && typeof map === "object" && !Array.isArray(map)) {
    const keys = Object.keys(map);
    const entries = map as Record<string, unknown>;
    if (importer || keys.some(key => key.startsWith("."))) {
      if (!importer && keys.some(key => !key.startsWith("."))) invalidConfig(manifest, 'Mixed subpaths and conditions in "exports".');
      if (!subpath.includes("*") && !subpath.endsWith("/") && Object.hasOwn(entries, subpath)) {
        return {key: subpath, value: entries[subpath], importer};
      }
      // Exact matches win. For patterns the longest prefix wins first,
      // followed by the longest suffix, independent of declaration order.
      let best: Match | undefined;
      let prefix = -1;
      for (const key of keys) {
        const star = key.indexOf("*");
        if (star < 0 || star !== key.lastIndexOf("*") || subpath.length < key.length) continue;
        if (star < prefix || (star === prefix && best && key.length <= best.key.length)) continue;
        const suffix = key.slice(star + 1);
        if (!subpath.startsWith(key.slice(0, star)) || !subpath.endsWith(suffix)) continue;
        best = {key, value: entries[key], importer, capture: subpath.slice(star, subpath.length - suffix.length)};
        prefix = star;
      }
      return best;
    }
  }
  if (subpath === "." && (typeof map === "string" || (map !== null && typeof map === "object"))) {
    return {key: ".", value: map, importer};
  }
}

function reservedPart(part: string) {
  return part === "." || part === ".." || part.toLowerCase() === "node_modules";
}

function invalidSegment(path: string, importCapture = false) {
  // A catch-all imports key can capture the leading '#'. Its selected
  // target still has to pass the ordinary file check after substitution.
  return /[\\%?*\0]/.test(path) || (!importCapture && path.includes("#")) ||
    path.split("/").some(part => !part || reservedPart(part));
}

// The manifest's own invalid segments take precedence over a bad capture.
// Decode ASCII escapes only for this check, never for filesystem access.
function invalidPatternTarget(value: string) {
  return value.slice(2).split(/[\\/]/).some(part => {
    if (part.length > 3 * "node_modules".length) return false;
    const decoded = part.replace(/%([\da-f]{2})/gi, (_, hex: string) =>
      String.fromCharCode(Number.parseInt(hex, 16)));
    return reservedPart(decoded);
  });
}

function select(value: unknown, match: Match, manifest: string, conditions: ReadonlySet<string>): string | null | undefined {
  if (typeof value === "string") {
    const {capture, key, importer} = match;
    if (!value.startsWith("./") || (capture !== undefined && invalidPatternTarget(value))) {
      invalidTarget(manifest, key, value, importer);
    }
    if (capture !== undefined && invalidSegment(capture, !!importer)) {
      const request = key.replace("*", () => capture);
      const field = importer ? "imports" : "exports";
      throw moduleError("ERR_INVALID_MODULE_SPECIFIER",
        'Invalid module "' + request + '" request is not a valid match in pattern "' + key +
        '" for the "' + field + '" resolution of ' + manifest + (importer ? " imported from " + importer : ""));
    }
    // Keep wildcard expansion within the application's binary task budget.
    // A repeated star must never turn a short manifest into a huge allocation.
    let length = value.length;
    const target = capture === undefined ? value : value.replaceAll("*", () => {
      length += capture.length - 1;
      if (length > 8 * 1024 * 1024) invalidTarget(manifest, key, value, importer);
      return capture;
    });
    if (invalidSegment(target.slice(2))) invalidTarget(manifest, key, value, importer);
    return target;
  }
  if (value === null) return null;
  if (Array.isArray(value)) {
    if (!value.length) return null;
    let last: Error | null | undefined;
    // Fall back only for invalid target syntax, unmatched conditions or null.
    // The first valid target wins even if its file does not exist.
    for (const item of value) {
      try {
        const result = select(item, match, manifest, conditions);
        if (result === undefined) continue;
        if (result !== null) return result;
        last = null;
      } catch (error) {
        if (!(error instanceof Error) || !("code" in error) || error.code !== "ERR_INVALID_PACKAGE_TARGET") throw error;
        last = error;
      }
    }
    if (last instanceof Error) throw last;
    return last;
  }
  if (typeof value !== "object") invalidTarget(manifest, match.key, value, match.importer);
  const entries = Object.entries(value);
  if (entries.some(([key]) => /^(0|[1-9]\d*)$/.test(key) && Number(key) < 0xffffffff)) {
    invalidConfig(manifest, '"exports" cannot contain numeric property keys.');
  }
  for (const [key, item] of entries) {
    if (key !== "default" && !conditions.has(key)) continue;
    const result = select(item, match, manifest, conditions);
    if (result !== undefined) return result;
  }
}

export function packageTarget(
  map: unknown, subpath: string, manifest: string, conditions: readonly string[], importer?: string,
) {
  const match = matchPackage(map, subpath, manifest, importer);
  const target = match && select(match.value, match, manifest, new Set(conditions));
  if (!target) {
    if (importer) {
      throw moduleError("ERR_PACKAGE_IMPORT_NOT_DEFINED",
        'Package import specifier "' + subpath + '" is not defined in package ' + manifest + " imported from " + importer);
    }
    const message = subpath === "." ? 'No "exports" main defined in ' :
      "Package subpath '" + subpath + "' is not defined by \"exports\" in ";
    throw Object.assign(new Error(message + manifest), {code: "ERR_PACKAGE_PATH_NOT_EXPORTED"});
  }
  return target;
}
