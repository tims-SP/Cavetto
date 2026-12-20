// Spec: docs/specs/node-compat.md
import { posix } from "node:path";

type MainFormat = "commonjs" | "module";
type MainFactory = (
  exports: unknown,
  require: unknown,
  module: unknown,
  __filename: string,
  __dirname: string,
) => void;
interface MainEntry {
  readonly format: MainFormat;
  readonly factory: MainFactory;
}

const entries = new Map<string, MainEntry>();

function isRelativeEntry(value: unknown): value is [string, MainFormat, MainFactory] {
  if (!Array.isArray(value) || value.length !== 3) return false;
  const [path, format, factory] = value;
  if (typeof path !== "string" || typeof format !== "string" || typeof factory !== "function") {
    return false;
  }
  if (format !== "commonjs" && format !== "module") return false;
  if (path.includes("\\")) return false;
  if (!path.startsWith("./")) return false;
  if (!(path.endsWith(".cjs") || path.endsWith(".mjs"))) return false;
  if ((format === "commonjs") !== path.endsWith(".cjs")) return false;
  const segments = path.slice(2).split("/");
  if (segments.length === 0) return false;
  for (const segment of segments) {
    if (segment === "" || segment === "." || segment === "..") return false;
  }
  if (segments[segments.length - 1] === (format === "commonjs" ? ".cjs" : ".mjs")) return false;
  return true;
}

export function installMainEntries(): void {
  const g = globalThis as { __cavettoInstallMainEntries?: unknown };
  let installed = false;
  Object.defineProperty(g, "__cavettoInstallMainEntries", {
    configurable: true,
    enumerable: false,
    writable: false,
    value: (input: unknown) => {
      if (installed) throw new Error("Entry factories already installed");
      if (!Array.isArray(input)) throw new TypeError("expected an array of entry tuples");
      const staged = new Map<string, MainEntry>();
      for (const tuple of input) {
        if (!isRelativeEntry(tuple)) throw new TypeError("invalid entry tuple");
        const [path, format, factory] = tuple;
        const resolved = posix.resolve(process.cwd(), path);
        if (staged.has(resolved) || entries.has(resolved)) {
          throw new Error(`duplicate entry: ${resolved}`);
        }
        staged.set(resolved, Object.freeze({ format, factory }));
      }
      installed = true;
      delete g.__cavettoInstallMainEntries;
      for (const [key, entry] of staged) entries.set(key, entry);
    },
  });
}

export function mainEntry(filename: string) {
  return entries.get(filename);
}

export function mainURLs(){
  return Array.from(entries.keys(),path=>require("./url-helpers.ts").pathToFileURL(path).href as string);
}
