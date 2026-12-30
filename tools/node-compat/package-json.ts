// Spec: docs/specs/node-compat.md
import {posix as path} from "node:path";
import {fileURLToPath, pathToFileURL} from "./url-helpers.ts";
import {invalidType, moduleError} from "./module-errors.ts";

type Files = Pick<typeof import("node:fs"), "readFileSync"|"statSync"|"realpathSync">;
function* ancestors(file:string) {
  let dir = file.endsWith("/") ? path.normalize(file).replace(/\/$/, "") || "/" : path.dirname(file);
  for (;;) {
    yield dir;
    if (dir === "/") return;
    dir = path.dirname(dir);
  }
}
function nearest(fs:Files, file:string) {
  for (const dir of ancestors(file)) {
    if (path.basename(dir) === "node_modules") break;
    const manifest = path.join(dir, "package.json");
    if (!fs.statSync(manifest, {throwIfNoEntry:false})?.isFile()) continue;
    const text = fs.readFileSync(manifest, "utf8");
    try {
      const data:unknown = JSON.parse(text.replace(/^\uFEFF/, ""));
      // A manifest without a usable map still ends the package scope.
      if (data && typeof data === "object") return {manifest, data};
      return;
    } catch {
      throw moduleError("ERR_INVALID_PACKAGE_CONFIG", "Invalid package config "+manifest+".");
    }
  }
}

// Internal names use the actual caller's nearest package, never lookup
// roots supplied to require.resolve() or an enclosing dependency's map.
export function packageImports(fs: Files, file: string, id: string) {
  if (!path.isAbsolute(file)) return;
  const scope = nearest(fs, file);
  if (!scope) return;
  const data = scope.data as Record<string, unknown>;
  if (!Object.hasOwn(data, "imports") || data.imports == null) return;
  if (id === "#" || id.endsWith("/")) {
    throw moduleError("ERR_INVALID_MODULE_SPECIFIER",
      'Invalid module "' + id + '" is not a valid internal imports specifier name imported from ' + file);
  }
  return {manifest: scope.manifest, map: data.imports};
}

// A caller can reference its own named package only through the nearest
// package scope. Never walk beyond a node_modules boundary for this lookup.
export function packageSelf(fs: Files, file: string, name: string) {
  if (!name || !path.isAbsolute(file)) return;
  const scope = nearest(fs, file);
  if (!scope) return;
  const data = scope.data as Record<string, unknown>;
  if (!Object.hasOwn(data, "name") || data.name !== name ||
      !Object.hasOwn(data, "exports") || data.exports == null) return;
  return {manifest: scope.manifest, map: data.exports};
}

function barePackage(fs:Files, id:string, base:URL) {
  if (base.protocol !== "file:") throw moduleError("ERR_INVALID_URL", "Invalid URL");
  const from = fileURLToPath(base);
  const parts = id.split("/");
  const scoped = id.startsWith("@");
  const name = parts.slice(0, scoped ? 2 : 1).join("/");
  if ((scoped && !parts[1]) || name.startsWith(".") || /[%\\]/.test(name)) {
    throw moduleError("ERR_INVALID_MODULE_SPECIFIER",
      'Invalid module "' + id + '" is not a valid package name imported from ' + from);
  }
  const local = packageSelf(fs, from, name);
  if (local) return local.manifest;
  for (const dir of ancestors(from)) {
    if (!name) break;
    const target = path.join(dir, "node_modules", name);
    if (fs.statSync(target, {throwIfNoEntry:false})?.isDirectory()) return path.join(target, "package.json");
  }
  throw moduleError("ERR_MODULE_NOT_FOUND", "Cannot find package '"+name+"' imported from "+from);
}

// Node 24 treats a package subpath and the concrete file it resolves to
// differently. Only consult the realm's private files, never the build host.
export function findPackageJSON(specifier:unknown, base:unknown = "data:") {
  if (!arguments.length) throw moduleError("ERR_MISSING_ARGS", 'The "specifier" argument must be specified');
  let id:string;
  try {id = `${specifier}`;} catch {throw invalidType("specifier", "string", specifier);}
  if (!(base instanceof URL) && typeof base !== "string") throw invalidType("base", "string", base);
  let parent:URL;
  try {parent = base instanceof URL ? base : path.isAbsolute(base) ? pathToFileURL(base) : new URL(base);}
  catch {throw moduleError("ERR_INVALID_URL", "Invalid URL");}
  const fs = process.getBuiltinModule("fs");
  if (!fs) throw moduleError("ERR_MODULE_NOT_FOUND", "No application filesystem");
  if (!id.startsWith("/") && !/^\.{1,2}(?:\/|$)/.test(id)) {
    try {new URL(id);}
    catch {return barePackage(fs, id, parent);}
  }
  let url:URL;
  try {url = new URL(id, parent);}
  catch {throw moduleError("ERR_UNSUPPORTED_RESOLVE_REQUEST", "Failed to resolve module specifier "+id+" from "+parent);}
  if (/%(?:2f|5c)/i.test(url.pathname)) throw moduleError("ERR_INVALID_MODULE_SPECIFIER", "Invalid module "+url.href);
  const target = fileURLToPath(url);
  const file = target.replace(/\/$/, "") || "/";
  const stat = fs.statSync(file, {throwIfNoEntry:false});
  if (!stat) throw moduleError("ERR_MODULE_NOT_FOUND", "Cannot find module '"+target+"' imported from "+parent);
  const resolved = stat.isDirectory() ? target : fs.realpathSync(file)+(target.endsWith("/") ? "/" : "");
  return nearest(fs, resolved)?.manifest ?? resolved;
}
