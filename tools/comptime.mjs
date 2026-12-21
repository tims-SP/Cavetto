import babel from "@babel/core";
import { build, transform } from "esbuild";
import path from "node:path";
import fs from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { snapshotData } from "./constant-data.mjs";
import vm from "node:vm";
import { createRequire } from "node:module";

const t = babel.types;
const helperFile = fileURLToPath(new URL("./define-macro.ts", import.meta.url));
const macroFile = /\.macro\.(?:[cm]?ts|[cm]?js)$/;
const globals = new Set([
  "Math", "Date", "JSON", "Number", "String", "Boolean", "BigInt",
  "Array", "Object", "Map", "Set", "RegExp", "Error", "TypeError",
  "Uint8Array", "ArrayBuffer", "DataView", "parseInt", "parseFloat", "isNaN",
  "Infinity", "NaN", "undefined", "Promise",
]);

export const isMacroFile = file => macroFile.test(file);
export const isBuildOnlyFile = file => isMacroFile(file) || file === helperFile ||
  file === fileURLToPath(new URL("./constant-data.mjs", import.meta.url));
const inside = (p, root) => p === root || Boolean(p.findParent(parent => parent === root));
const isMarker = p => p.isCallExpression() && p.get("callee").isIdentifier({ name: "comptime" }) &&
  !p.scope.getBinding("comptime");

function error(file, p, message) {
  const loc = p.node?.loc?.start;
  return new Error(`[comptime] ${file}:${loc?.line ?? 1}:${(loc?.column ?? 0) + 1}: ${message}`);
}

// Only immutable scalar initializers from application scope may be captured.
// Babel evaluates the approved subset; never execute arbitrary application initializers.
function unwrapType(p) {
  while (p.isTSAsExpression() || p.isTSSatisfiesExpression() || p.isTSTypeAssertion() ||
      p.isTSNonNullExpression() || p.isParenthesizedExpression()) p = p.get("expression");
  return p;
}

function staticExpression(p, seen = new Set()) {
  p = unwrapType(p);
  if (p.isNumericLiteral() || p.isStringLiteral() || p.isBooleanLiteral() || p.isNullLiteral()) return true;
  if (p.isIdentifier()) {
    const b = p.scope.getBinding(p.node.name);
    if (!b || b.kind !== "const" || !b.constant || !b.path.isVariableDeclarator() ||
        !b.path.get("id").isIdentifier() || !b.path.node.init || seen.has(b) ||
        b.path.node.start >= p.node.start) return false;
    seen.add(b);
    const ok = staticExpression(b.path.get("init"), seen);
    seen.delete(b);
    return ok;
  }
  if (p.isUnaryExpression()) {
    return ["+", "-", "~", "!"].includes(p.node.operator) && staticExpression(p.get("argument"), seen);
  }
  if (p.isBinaryExpression() || p.isLogicalExpression()) {
    return !["in", "instanceof"].includes(p.node.operator) &&
      staticExpression(p.get("left"), seen) && staticExpression(p.get("right"), seen);
  }
  if (p.isConditionalExpression()) {
    return ["test", "consequent", "alternate"].every(key => staticExpression(p.get(key), seen));
  }
  if (p.isTemplateLiteral()) return p.get("expressions").every(q => staticExpression(q, seen));
  return false;
}

// Type annotations are only an editor aid; they cannot mint provenance.
function claimsBrand(node) {
  let found = false;
  if (node) t.traverseFast(node, n => {
    if (t.isTSTypeReference(n)) {
      const name = t.isTSQualifiedName(n.typeName) ? n.typeName.right.name : n.typeName.name;
      if (name === "CompileTime") found = true;
    }
    if (t.isTSImportType(n) && (n.qualifier?.name === "CompileTime" || n.qualifier?.right?.name === "CompileTime")) found = true;
  });
  return found;
}

function rejectBrandCast(file, p) {
  let forged = false;
  t.traverseFast(p.node, n => {
    if ((t.isTSAsExpression(n) || t.isTSTypeAssertion(n)) && claimsBrand(n.typeAnnotation)) forged = true;
  });
  if (forged) throw error(file, p, "A CompileTime type assertion cannot create a constant; use a real macro or comptime()");
}

const transparent = (p, child) => (p.isTSAsExpression() || p.isTSSatisfiesExpression() ||
  p.isTSTypeAssertion() || p.isTSNonNullExpression() || p.isParenthesizedExpression()) &&
  p.node.expression === child.node;

// Classify the original references before any macro calls are replaced.
// Unknown runtime uses are conservatively treated as possible mutation/escape.
function classifyUse(ref, buildCalls) {
  if (ref.findParent(p => buildCalls.has(p) || p.isTSType())) return { kind: "build", ref };
  let p = ref;
  const keys = [];
  for (;;) {
    const parent = p.parentPath;
    if (!parent) break;
    if (transparent(parent, p)) { p = parent; continue; }
    if (!(parent.isMemberExpression() || parent.isOptionalMemberExpression()) || parent.node.object !== p.node) break;
    const property = parent.get("property");
    if (!parent.node.computed && property.isIdentifier()) keys.push(property.node.name);
    else if (property.isStringLiteral() || property.isNumericLiteral()) keys.push(String(property.node.value));
    else return { kind: "escape", ref };
    p = parent;
  }
  const parent = p.parentPath;
  if (!keys.length && parent?.isVariableDeclarator() && parent.node.init === p.node &&
      parent.get("id").isIdentifier()) {
    const alias = parent.scope.getBinding(parent.node.id.name);
    if (alias?.kind === "const" && alias.constant) return { kind: "alias", alias, ref };
  }
  if (keys.length && !p.findParent(q =>
    (q.isAssignmentExpression() && inside(p, q.get("left"))) ||
    (q.isUpdateExpression() && inside(p, q.get("argument"))) ||
    (q.isUnaryExpression({ operator: "delete" }) && inside(p, q.get("argument"))) ||
    ((q.isForInStatement() || q.isForOfStatement()) && inside(p, q.get("left"))) ||
    ((q.isCallExpression() || q.isOptionalCallExpression() || q.isNewExpression()) && inside(p, q.get("callee"))) ||
    (q.isTaggedTemplateExpression() && inside(p, q.get("tag")))
  )) return { kind: "read", keys, ref };
  return { kind: "escape", ref };
}

function verifyStructured(file, binding, value, uses, seen = new Set()) {
  if (seen.has(binding)) return;
  seen.add(binding);
  if (binding.path.parentPath?.parentPath?.isExportNamedDeclaration()) {
    throw error(file, binding.path, "Compile-time object escapes through an export; only unescaped data can feed another macro");
  }
  for (const use of uses.get(binding) ?? []) {
    if (use.kind === "build") continue;
    if (use.kind === "alias") {
      verifyStructured(file, use.alias, value, uses, seen);
      continue;
    }
    if (use.kind === "read") {
      let part = value;
      let known = true;
      for (const key of use.keys) {
        const d = part !== null && typeof part === "object" ? Object.getOwnPropertyDescriptor(part, key) : undefined;
        if (!d || !("value" in d)) { known = false; break; }
        part = d.value;
      }
      if (known && (part === null || typeof part !== "object")) continue;
    }
    throw error(file, use.ref, "Compile-time object has a runtime mutation or escape; only unescaped data can feed another macro");
  }
}

// Provenance is attached to genuine replacement nodes, never to a TS brand.
function findOrigin(file, ref, binding, origins, importedConstants, seen = new Set()) {
  if (importedConstants.has(binding)) return { binding, value: importedConstants.get(binding) };
  if (!binding || binding.kind !== "const" || !binding.constant || seen.has(binding) ||
      !binding.path.isVariableDeclarator() || !binding.path.get("id").isIdentifier() ||
      !binding.path.node.init || binding.path.node.start >= ref.node.start) return null;
  seen.add(binding);
  const raw = binding.path.get("init");
  rejectBrandCast(file, raw);
  const init = unwrapType(raw);
  if (origins.has(init.node)) return { binding, value: origins.get(init.node) };
  if (init.isIdentifier()) return findOrigin(file, init, init.scope.getBinding(init.node.name), origins, importedConstants, seen);
  return null;
}

function capturedValue(file, ref, binding, origins, uses, importedConstants) {
  const origin = findOrigin(file, ref, binding, origins, importedConstants);
  if (origin) {
    if (origin.value !== null && typeof origin.value === "object") {
      verifyStructured(file, origin.binding, origin.value, uses);
    }
    return origin.value;
  }
  if (binding?.path.isVariableDeclarator() && claimsBrand(binding.path.node.id.typeAnnotation)) {
    throw error(file, ref, "A CompileTime type annotation cannot create a constant; use a real macro or comptime()");
  }

  if (!binding || binding.kind !== "const" || !binding.constant ||
      !binding.path.isVariableDeclarator() || !binding.path.get("id").isIdentifier() ||
      !binding.path.node.init || binding.path.node.start >= ref.node.start ||
      !staticExpression(binding.path.get("init"))) {
    throw error(file, ref, `'${ref.node.name}' is a runtime variable; use a static scalar or move the computation into comptime()`);
  }
  const v = unwrapType(binding.path.get("init")).evaluate();
  if (!v.confident || !(v.value === null || ["number", "string", "boolean"].includes(typeof v.value))) {
    throw error(file, ref, `'${ref.node.name}' is not a statically known scalar`);
  }
  return v.value;
}

// Values reaching this function have already passed snapshotData.
function resultNode(value) {
  if (value === undefined) return t.unaryExpression("void", t.numericLiteral(0));
  if (value === null || typeof value !== "object") return t.valueToNode(value);
  if (Array.isArray(value)) return t.arrayExpression(value.map(resultNode));
  return t.objectExpression(Object.keys(value).map(key =>
    t.objectProperty(t.stringLiteral(key), resultNode(value[key]), key === "__proto__")));
}

/** @param {{trusted?: boolean, record?: (file: string, bytes: Uint8Array) => void}} [options] */
export function createComptime({ trusted = false, record } = {}) {
  const modules = new Map();
  const declarations = new Map();
  const links = new Map();
  const token = Math.random().toString(36).slice(2);
  const sources = new Map();
  async function readInput(file) {
    if (!sources.has(file)) sources.set(file, fs.readFile(file));
    const bytes = await sources.get(file);
    record?.(file, bytes);
    return bytes;
  }

  function isConstantHelper(file, specifier) {
    if (path.resolve(path.dirname(file), specifier) === helperFile) return true;
    if (specifier !== "@cavetto/sdk/comptime") return false;
    return createRequire(file).resolve(specifier) === helperFile;
  }

  // Only direct named export const X = defineConstant(...) declarations mint
  // constants. The callee must be the actual build-only helper, not its TS type.
  async function constantNames(file) {
    if (!declarations.has(file)) declarations.set(file, (async () => {
      const source = (await readInput(file)).toString("utf8");
      const ast = babel.parseSync(source, { filename: file, babelrc: false, configFile: false,
        parserOpts: {plugins: /\.[cm]?ts$/.test(file) ? ["typescript"] : []} });
      const names = new Set();
      babel.traverse(ast, {
        ExportNamedDeclaration(p) {
          const decl = p.get("declaration");
          if (!decl.isVariableDeclaration({kind: "const"})) return;
          for (const d of decl.get("declarations")) {
            const init = d.get("init");
            if (!d.get("id").isIdentifier() || !init.isCallExpression() || !init.get("callee").isIdentifier()) continue;
            const binding = init.scope.getBinding(init.node.callee.name);
            const spec = binding?.path;
            if (spec?.isImportSpecifier() && spec.node.imported.name === "defineConstant" &&
                isConstantHelper(file, spec.parentPath.node.source.value)) {
              names.add(d.node.id.name);
            }
          }
        },
      });
      return names;
    })());
    return declarations.get(file);
  }

  function link(from, to) {
    const reaches = (file, seen = new Set()) => {
      if (file === from) return true;
      if (seen.has(file)) return false;
      seen.add(file);
      return [...(links.get(file) ?? [])].some(child => reaches(child, seen));
    };
    if (reaches(to)) throw new Error(`Circular macro module dependency: ${from} -> ${to}`);
    if (!links.has(from)) links.set(from, new Set());
    links.get(from).add(to);
  }

  async function loadModule(file) {
    if (!modules.has(file)) {
      modules.set(file, (async () => {
        const watchFiles = new Set([file]);
        const out = await build({
          entryPoints: [file], bundle: true, platform: "node", format: "esm",
          target: "node22", write: false, metafile: true, logLevel: "silent",
          plugins: [{ name: "shared-macro-modules", setup(build) {
            // The provenance check must agree with esbuild's actual resolution,
            // including project tsconfig paths; an alias cannot mint constants.
            const checkingHelper = {};
            build.onResolve({ filter: /^@cavetto\/sdk\/comptime$/ }, async args => {
              if (args.pluginData === checkingHelper) return;
              const resolved = await build.resolve(args.path, { importer: args.importer,
                resolveDir: args.resolveDir, kind: args.kind, pluginData: checkingHelper });
              if (resolved.errors.length) return { errors: resolved.errors };
              if (resolved.path !== helperFile || resolved.external) throw new Error("SDK comptime helper must resolve to the actual compiler helper");
              return { path: resolved.path };
            });
            build.onResolve({filter: /\.macro(?:\.[cm]?[jt]s)?$/}, async args => {
              if (args.kind === "entry-point") return;
              if (args.kind !== "import-statement" || !macroFile.test(args.path) || !/^\.\.?\//.test(args.path)) {
                throw new Error("Use an explicit static relative .macro.ts/.macro.js import");
              }
              const child = await fs.realpath(path.resolve(args.resolveDir, args.path));
              link(file, child);
              const loaded = await loadModule(child);
              for (const dep of loaded.watchFiles) watchFiles.add(dep);
              // Preserve one ESM identity per canonical macro file, even when
              // different macro entries import the same constant module.
              return {path: loaded.url, external: true};
            });
            build.onLoad({ filter: /.*/, namespace: "file" }, async ({ path: input }) => ({
              contents: await readInput(input), loader: "default", resolveDir: path.dirname(input),
            }));
          }}],
        });
        for (const input of Object.keys(out.metafile.inputs)) watchFiles.add(path.resolve(input));
        const code = out.outputFiles[0].text + `\n// comptime ${token} ${file}\n`;
        const url = "data:text/javascript;base64," + Buffer.from(code).toString("base64");
        const exports = await import(url);
        const constants = new Map();
        for (const name of await constantNames(file)) constants.set(name, snapshotData(exports[name]));
        return {exports, constants, url, watchFiles};
      })());
    }
    return modules.get(file);
  }

  async function evaluate(expression, bindings, file, allowAsync) {
    const compiled = await transform(`(${expression})`, { loader: "ts", target: "node22", sourcefile: file, logLevel: "silent" });
    // Runs explicitly trusted build code, not a security sandbox.
    const value = vm.runInNewContext('"use strict";\n' + compiled.code, bindings, { timeout: 3000, filename: file });
    if (value && typeof value.then === "function") {
      if (!allowAsync) {
        Promise.resolve(value).catch(() => {});
        throw new Error("An async macro requires await or an explicit comptime(async () => ...)");
      }
      let timer;
      try {
        return await Promise.race([
          value,
          new Promise((_, reject) => { timer = setTimeout(() => reject(new Error("Macro promise timed out")), 3000); }),
        ]);
      } finally { clearTimeout(timer); }
    }
    return value;
  }

  return async function compileComptime(source, file, sourceMaps = false) {
    if (!source.includes("comptime") && !source.includes(".macro.")) return null;
    const parserPlugins = [];
    if (/\.[cm]?tsx?$/.test(file)) parserPlugins.push("typescript");
    if (/\.[jt]sx$/.test(file)) parserPlugins.push("jsx");
    const config = { filename: file, babelrc: false, configFile: false };
    const ast = babel.parseSync(source, { ...config, parserOpts: { plugins: parserPlugins } });
    const imports = [];
    const macroBindings = new Map();
    const constantBindings = new Map();
    const importedConstants = new Map();
    const calls = [];
    const inline = new Set();

    babel.traverse(ast, {
      ImportDeclaration(p) {
        const name = p.node.source.value;
        if (!macroFile.test(name)) return;
        if (p.node.importKind === "type") return;
        if (!/^\.\.?\//.test(name) || p.node.specifiers.length === 0) throw error(file, p, "Use a relative named/default macro import");
        const module = path.resolve(path.dirname(file), name);
        for (const spec of p.get("specifiers")) {
          if (spec.node.importKind === "type" || !(spec.isImportSpecifier() || spec.isImportDefaultSpecifier())) {
            throw error(file, spec, "Only named/default macro value imports are supported");
          }
          const binding = p.scope.getBinding(spec.node.local.name);
          const name = spec.isImportDefaultSpecifier() ? "default" : spec.node.imported.name ?? spec.node.imported.value;
          macroBindings.set(binding, { module, name });
        }
        imports.push(p);
      },
      CallExpression(p) {
        if (!isMarker(p)) return;
        if (p.node.arguments.length !== 1 ||
            !(p.get("arguments.0").isArrowFunctionExpression() || p.get("arguments.0").isFunctionExpression()) ||
            p.get("arguments.0").node.params.length !== 0) {
          throw error(file, p, "comptime expects one zero-argument function");
        }
        if (p.findParent(isMarker)) throw error(file, p, "Nested comptime calls are not supported");
        inline.add(p);
      },
    });

    if (!trusted && (imports.length || inline.size)) {
      throw error(file, imports[0] ?? [...inline][0], "Compile-time execution requires --trusted-comptime");
    }
    const watchFiles = new Set();
    for (const [binding, entry] of macroBindings) {
      entry.module = await fs.realpath(entry.module);
      watchFiles.add(entry.module);
      if ((await constantNames(entry.module)).has(entry.name)) {
        constantBindings.set(binding, entry);
        macroBindings.delete(binding);
      }
    }
    const withinInline = p => Boolean(p.findParent(q => inline.has(q)));
    for (const [binding] of macroBindings) {
      for (const ref of binding.referencePaths) {
        if (withinInline(ref)) continue;
        if (!ref.parentPath.isCallExpression() || ref.parentPath.node.callee !== ref.node) {
          throw error(file, ref, "A macro import must be called directly or used inside comptime()");
        }
      }
      if (binding.constantViolations.length) throw error(file, binding.path, "Cannot reassign a macro import");
    }

    babel.traverse(ast, {
      ReferencedIdentifier(p) {
        if (p.node.name === "comptime" && !p.scope.getBinding("comptime") && !isMarker(p.parentPath)) {
          throw error(file, p, "comptime is a compile-time marker, not a runtime value");
        }
      },
      CallExpression: {
        exit(p) {
          if (inline.has(p)) calls.push({ p });
          else if (!withinInline(p) && p.get("callee").isIdentifier()) {
            const macro = macroBindings.get(p.scope.getBinding(p.node.callee.name));
            if (macro) calls.push({ p, macro });
          }
        },
      },
    });

    if (!imports.length && !calls.length) return null;
    const origins = new WeakMap();
    const uses = new Map();
    const buildCalls = new Set(calls.map(({ p }) => p));
    babel.traverse(ast, {
      VariableDeclarator(p) {
        if (!p.get("id").isIdentifier()) return;
        const binding = p.scope.getBinding(p.node.id.name);
        if (binding?.kind === "const") uses.set(binding, binding.referencePaths.map(ref => classifyUse(ref, buildCalls)));
      },
    });
    const loadedModule = async module => {
      const loaded = await loadModule(module);
      for (const dependency of loaded.watchFiles) watchFiles.add(dependency);
      return loaded;
    };
    const macroValue = async ({ module, name }) => {
      const { exports } = await loadedModule(module);
      if (!Object.hasOwn(exports, name)) throw new Error(`No macro export '${name}' in ${module}`);
      if (typeof exports[name] !== "function") throw new Error(`Macro export '${name}' is not a function or explicit defineConstant declaration`);
      return exports[name];
    };
    const runtimeConstants = [];
    for (const [binding, entry] of constantBindings) {
      if (binding.constantViolations.length) throw error(file, binding.path, "Cannot reassign a compile-time constant import");
      uses.set(binding, binding.referencePaths.map(ref => classifyUse(ref, buildCalls)));
      if (!binding.referencePaths.length) continue;
      const { constants } = await loadedModule(entry.module);
      const value = constants.get(entry.name);
      importedConstants.set(binding, value);
      if (value !== null && typeof value === "object") verifyStructured(file, binding, value, uses);
      if (uses.get(binding).some(use => use.kind !== "build")) {
        runtimeConstants.push(t.variableDeclarator(t.identifier(binding.identifier.name), resultNode(value)));
      }
    }

    for (const { p, macro } of calls) {
      const bindings = Object.create(null);
      const captures = new Map();
      const inspect = (ref, root) => {
        if (ref.findParent(q => q.isTSType())) return;
        const name = ref.node.name;
        const binding = ref.scope.getBinding(name);
        if (binding && inside(binding.path, root)) return;
        if (!binding && globals.has(name)) return;
        captures.set(name, { ref, binding });
      };
      const roots = macro ? p.get("arguments") : [p.get("arguments.0")];
      for (const root of roots) {
        rejectBrandCast(file, root);
        if (root.isThisExpression() || root.isSuper() || root.isMetaProperty()) {
          throw error(file, root, "Cannot capture application this/super/meta properties");
        }
        if (root.isReferencedIdentifier()) inspect(root, root);
        const checkWrites = (p, target) => {
          for (const name of Object.keys(t.getBindingIdentifiers(target.node))) {
            const b = p.scope.getBinding(name);
            if (!b || !inside(b.path, root)) throw error(file, target, `Cannot write application variable '${name}' during comptime`);
          }
        };
        if (root.isAssignmentExpression()) checkWrites(root, root.get("left"));
        if (root.isUpdateExpression()) checkWrites(root, root.get("argument"));
        root.traverse({
          AssignmentExpression(p) { checkWrites(p, p.get("left")); },
          UpdateExpression(p) { checkWrites(p, p.get("argument")); },
          "ForInStatement|ForOfStatement"(p) {
            if (!p.get("left").isVariableDeclaration()) checkWrites(p, p.get("left"));
          },
          ReferencedIdentifier(ref) { inspect(ref, root); },
          ThisExpression(ref) { throw error(file, ref, "Cannot capture application this"); },
          Super(ref) { throw error(file, ref, "Cannot capture application super"); },
          MetaProperty(ref) { throw error(file, ref, "Cannot capture application meta properties"); },
        });
      }
      for (const [name, { ref, binding }] of captures) {
        const imported = macroBindings.get(binding);
        bindings[name] = imported ? await macroValue(imported) : capturedValue(file, ref, binding, origins, uses, importedConstants);
      }
      try {
        let expression;
        if (macro) {
          const name = p.scope.generateUidIdentifier("comptimeMacro").name;
          const fn = await macroValue(macro);
          if (typeof fn !== "function") throw new Error("Macro export must be a function");
          bindings[name] = fn;
          expression = `${name}(${roots.map(root => root.toString()).join(", ")})`;
        } else {
          expression = `(${roots[0].toString()})()`;
        }
        const awaited = macro && p.parentPath.isAwaitExpression() && p.parentPath.node.argument === p.node;
        const result = await evaluate(expression, bindings, file, !macro || awaited);
        const replacement = awaited ? p.parentPath : p;
        const snapshot = snapshotData(result);
        replacement.replaceWith(resultNode(snapshot));
        origins.set(replacement.node, snapshot);
      } catch (cause) {
        throw error(file, p, cause instanceof Error ? cause.message : String(cause));
      }
    }
    for (const p of imports) p.remove();
    if (runtimeConstants.length) ast.program.body.unshift(t.variableDeclaration("const", runtimeConstants));
    const result = babel.transformFromAstSync(ast, source, { ...config, sourceMaps });
    return { code: result.code, map: result.map, watchFiles: [...watchFiles] };
  };
}
