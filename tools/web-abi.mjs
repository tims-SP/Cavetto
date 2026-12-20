// @ts-check
// Pure preflight shared by the repository, the packaged CLI and Web staging.
// No application, wasm-bindgen or decoder code is instantiated here.
import { inspectWebHost } from "../platforms/web/cavetto-wasi.js";

/** @param {string} name */
const bare = name => name.replace(/_[0-9a-f]{16}$/, "");

/**
 * Check the known static import format in cavetto-web-runtime.js. Aliases,
 * comments and references elsewhere in the script cannot fill missing imports.
 * @param {Iterable<string>} functions WASM function exports
 * @param {string} runtime
 */
export function checkWebImports(functions, runtime) {
  const host = new Set([...functions].filter(n => n.startsWith("cavetto_web_")).map(bare));
  if (!host.size) throw Error("Web host exports no cavetto_web_* functions");
  const imported = new Set();
  const source = runtime.replace(/\/\*[\s\S]*?\*\/|\/\/[^\r\n]*/g, " ");
  const declaration = /(?:^|[;\n\r])[ \t]*import\s*(?:[\w$]+\s*,\s*)?\{([^{}]*)\}\s*from\s*(["'])(?:\/pkg\/|\.\/)cavetto_rune_web_host\.js\2/g;
  for (const match of source.matchAll(declaration)) {
    for (const item of (match[1] ?? "").split(",")) {
      const name = item.trim().split(/\s+as\s+/)[0];
      if (name?.startsWith("cavetto_web_")) imported.add(bare(name));
    }
  }
  const missing = [...host].filter(n => !imported.has(n)).sort();
  const extra = [...imported].filter(n => !host.has(n)).sort();
  if (missing.length || extra.length) {
    const details = ["Web Preview ABI drift between wasm host and browser runtime"];
    if (missing.length) details.push("exported by host, unused by runtime: " + missing.join(", "));
    if (extra.length) details.push("imported by runtime, missing from host: " + extra.join(", "));
    throw Error(details.join("\n"));
  }
  return host.size;
}

/**
 * @param {Uint8Array<ArrayBuffer>} hostBytes
 * @param {Uint8Array<ArrayBuffer> | null} videoBytes
 * @param {string} [runtime] Absent while the source launcher stages just pkg/.
 */
export function verifyWebABI(hostBytes, videoBytes, runtime) {
  const functions = inspectWebHost(hostBytes, videoBytes);
  if (runtime !== undefined) return checkWebImports(functions, runtime);
}
