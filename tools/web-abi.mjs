// @ts-check
// Pure preflight shared by the repository, the packaged CLI and Web staging.
// No application, wasm-bindgen or decoder code is instantiated here.
import { createRequire } from "node:module";
import { hasWasiCommandExports, inspectWebHost } from "../platforms/web/cavetto-wasi.js";

/** @param {string} name */
const bare = name => name.replace(/_[0-9a-f]{16}$/, "");

/** @param {Uint8Array<ArrayBuffer>} bytes */
export function verifyWorkerABI(bytes) {
  try {
    if (hasWasiCommandExports(bytes)) return;
  } catch (cause) {
    throw new Error("Invalid SpiderMonkey Worker WASM", { cause });
  }
  throw new Error("SpiderMonkey Worker must export the _start function and memory");
}

/** @param {string} text @param {string} error */
function moduleBody(text, error) {
  // Parse the assets without running project configuration or evaluating JS.
  const { parseSync } = createRequire(import.meta.url)("@babel/core");
  try {
    return parseSync(text, { configFile: false, babelrc: false, sourceType: "module" }).program.body;
  } catch {
    throw Error(error + ": invalid JavaScript module");
  }
}

/** @param {string} text */
export function generatedImports(text) {
  const { types } = createRequire(import.meta.url)("@babel/core");
  /** @type {string[]} */
  const result = [];
  for (const statement of moduleBody(text, "Missing Web JS binding")) {
    types.traverseFast(statement, /** @param {import("@babel/types").Node} node */ node => {
      let specifier;
      if (node.type === "ImportDeclaration" || node.type === "ExportNamedDeclaration"
          || node.type === "ExportAllDeclaration" || node.type === "ImportExpression") {
        specifier = node.source;
      } else if (node.type === "CallExpression" && node.callee.type === "Import") {
        specifier = node.arguments[0];
      }
      if (specifier?.type !== "StringLiteral" || !specifier.value.startsWith(".")) return;
      if (text.slice(specifier.start ?? 0, specifier.end ?? 0).includes("\\")) {
        throw Error("Unexpected relative import escape in Web asset");
      }
      result.push(specifier.value);
    });
  }
  return result;
}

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
  let init = false;
  for (const node of moduleBody(runtime, "Web Preview ABI drift")) {
    if (node.type !== "ImportDeclaration") continue;
    const path = node.source.value;
    if (path !== "/pkg/cavetto_rune_web_host.js") {
      if (path.endsWith("/cavetto_rune_web_host.js")) throw Error("Web Preview ABI drift: wrong host URL " + path);
      continue;
    }
    for (const spec of node.specifiers) {
      if (spec.type === "ImportDefaultSpecifier") init = true;
      if (spec.type !== "ImportSpecifier") continue;
      const name = spec.imported.name ?? spec.imported.value;
      imported.add(name);
    }
  }
  if (!init) throw Error("Web Preview ABI drift: missing default Web host import");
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
  const body = moduleBody(binding, "Missing Web JS binding");
  const initializers = new Set();
  let initName;
  let inlineInit = false;
  const wrappers = new Set();
  const methods = new Set();
  for (const node of body) {
    if (node.type === "FunctionDeclaration" && node.async && !node.generator) initializers.add(node.id.name);
    if (node.type === "ExportDefaultDeclaration") {
      const fn = node.declaration;
      inlineInit = fn.type === "FunctionDeclaration" && fn.async && !fn.generator;
      if (fn.type === "Identifier") initName = fn.name;
    }
    if (node.type !== "ExportNamedDeclaration" || node.source) continue;
    for (const spec of node.specifiers) {
      if (spec.type === "ExportSpecifier" && spec.exported.name === "default") initName = spec.local.name;
    }
    const decl = node.declaration;
    if (decl?.type === "FunctionDeclaration" && !decl.async && !decl.generator) wrappers.add(decl.id.name);
    if (decl?.type !== "ClassDeclaration" || decl.id.name !== "CavettoCaptions") continue;
    for (const method of decl.body.body) {
      if (method.type === "ClassMethod" && !method.static && !method.computed && !method.async && !method.generator
          && (method.kind === "method" || method.kind === "constructor")) methods.add(method.key.name);
    }
  }
  if (!inlineInit && !initializers.has(initName)) throw Error("Missing Web JS binding default initializer");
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
