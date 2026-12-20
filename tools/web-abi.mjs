// @ts-check
// Pure preflight shared by the repository, the packaged CLI and Web staging.
// No application, wasm-bindgen or decoder code is instantiated here.
import { createRequire } from "node:module";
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
 * wasm-bindgen emits named functions and a CavettoCaptions class for the
 * distributed Web kit. Inspect this generated format without loading its JS.
 * @param {Iterable<string>} functions
 * @param {string} binding
 */
export function checkWebBinding(functions, binding) {
  // Use the SDK's build dependency without loading any project configuration.
  // Never evaluate a kit just to inspect its interface.
  const { parseSync } = createRequire(import.meta.url)("@babel/core");
  let file;
  try {
    file = parseSync(binding, { configFile: false, babelrc: false, sourceType: "module" });
  } catch {
    throw Error("Missing Web JS binding: invalid JavaScript module");
  }
  const wrappers = new Set();
  const methods = new Set();
  for (const node of file.program.body) {
    if (node.type !== "ExportNamedDeclaration") continue;
    const decl = node.declaration;
    if (decl?.type === "FunctionDeclaration") wrappers.add(decl.id.name);
    if (decl?.type !== "ClassDeclaration" || decl.id.name !== "CavettoCaptions") continue;
    for (const method of decl.body.body) {
      if (method.type === "ClassMethod" && !method.static && !method.computed
          && (method.kind === "method" || method.kind === "constructor")) methods.add(method.key.name);
    }
  }
  for (const name of functions) {
    if (name.startsWith("cavetto_web_") && !wrappers.has(bare(name))) {
      throw Error("Missing Web JS binding " + bare(name));
    }
  }
  for (const name of ["constructor", "text_at", "free"]) {
    if (!methods.has(name)) throw Error("Missing Web JS binding CavettoCaptions." + name);
  }
}

/**
 * @param {Uint8Array<ArrayBuffer>} hostBytes
 * @param {Uint8Array<ArrayBuffer> | null} videoBytes
 * @param {string} [runtime] Absent while the source launcher stages just pkg/.
 * @param {string} [binding] Absent when checking raw host builds before wasm-bindgen.
 */
export function verifyWebABI(hostBytes, videoBytes, runtime, binding) {
  const functions = inspectWebHost(hostBytes, videoBytes);
  if (binding !== undefined) checkWebBinding(functions, binding);
  if (runtime !== undefined) return checkWebImports(functions, runtime);
}
