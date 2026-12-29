// Shared by the Node build bootstrap and the packaged application CLI.
import babel from "@babel/core";
import { build } from "esbuild";
import { createHash } from "node:crypto";
import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

/** @param {Uint8Array | string} bytes */
function digest(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

/**
 * @param {string} file
 * @param {string} [root]
 * @param {typeof path} [paths]
 * @returns {string}
 */
export function workspaceRenderer(file, root = process.cwd(), paths = path) {
  if (file.startsWith(paths.resolve(root, "apps/solid") + paths.sep)) return "./solid-renderer.js";
  const renderer = paths.resolve(root, "renderers/solid.js");
  const specifier = paths.relative(paths.dirname(file), renderer).replaceAll("\\", "/");
  // Windows returns an absolute path when the source and renderer are on different drives.
  return paths.isAbsolute(specifier) || specifier.startsWith(".") ? specifier : "./" + specifier;
}

// Solid universal preserves the source position of the JSX tag, but creates
// a synthetic createComponent callee. The stack points at that callee. Carry
// the tag's position over to it so nested components resolve to their own line.
function componentLocations(renderer) {
  // Universal constructs fresh string literals for native elements. It drops
  // every position, including for <label/>. Preserve a unique opening tag
  // through that pass, including spread props, siblings and reordered children.
  // NUL cannot occur in an actual JSX name. These keys never leave Babel.
  const tags = new Map();
  return {
    name: "cavetto-component-locations",
    pre(file) {
      file.path.traverse({
        JSXElement({ node }) {
          const opening = node.openingElement.name;
          if (opening.type !== "JSXIdentifier" || !opening.loc || !/^[a-z]/.test(opening.name)
              || opening.name === "this") return;
          const key = "cavetto\0" + tags.size;
          tags.set(key, { name: opening.name, loc: opening.loc });
          opening.name = key;
          if (node.closingElement) node.closingElement.name.name = key;
        },
      });
    },
    post(file) {
      const imports = new Map();
      for (const item of file.ast.program.body) {
        if (item.type !== "ImportDeclaration" || item.source.value !== renderer) continue;
        for (const spec of item.specifiers) {
          if (spec.imported) imports.set(spec.local.name, spec.imported.name);
        }
      }
      file.path.traverse({
        CallExpression({ node }) {
          if (node.callee.loc) return;
          const method = imports.get(node.callee.name);
          let tag = node.arguments[0];
          if (method === "createElement") {
            const original = tags.get(tag?.value);
            if (!original) return;
            tags.delete(tag.value);
            tag.value = original.name;
            node.callee.loc = original.loc;
            if (node.arguments.length === 1) node.arguments.push(babel.types.nullLiteral());
            node.arguments.push(babel.types.booleanLiteral(true));
            return;
          }
          if (method !== "createComponent") return;
          while (tag?.type === "MemberExpression") tag = tag.object;
          if (tag?.loc) node.callee.loc = tag.loc;
        },
      });
      if (tags.size) throw new Error("Unable to locate JSX elements in " + file.opts.filename);
    },
  };
}

/**
 * Compile workspace, packaged UI Kit and third-party JSX using the same Solid transform.
 * Resolve the plugins from the compiler, including when npm nests the dependencies.
 * @param {boolean} release
 * @param {string | undefined} [renderer]
 * @param {Map<string,string>} [digests]
 * @returns {import("esbuild").Plugin}
 */
export function solidPlugin(release, renderer, digests) {
  return {
    name: "solid-universal-jsx",
    setup(builder) {
      builder.onLoad({ filter: /\.[jt]sx$/ }, async ({ path: file }) => {
        const source = await fs.readFile(file);
        digests?.set(file, digest(source));
        const rendererModule = renderer ?? workspaceRenderer(file);
        const compiled = await babel.transformAsync(source.toString("utf8"), {
          filename: file,
          sourceFileName: path.basename(file),
          sourceMaps: release ? false : "inline",
          babelrc: false,
          configFile: false,
          plugins: [
            [fileURLToPath(import.meta.resolve("@babel/plugin-transform-typescript")), {
              isTSX: true, allExtensions: true, allowDeclareFields: true,
              // Match verbatimModuleSyntax in the workspace and generated SDK projects.
              onlyRemoveTypeImports: file.endsWith(".tsx"),
            }],
            [fileURLToPath(import.meta.resolve("@solidjs/babel-plugin")), {
              generate: "universal",
              moduleName: rendererModule,
              dev: !release,
              builtIns: ["For", "Show", "Switch", "Match", "Repeat"],
            }],
            ...(release ? [] : [componentLocations(rendererModule)]),
          ],
        });
        if (!compiled?.code) throw new Error("No JSX output for " + file);
        return { contents: compiled.code, loader: "js", resolveDir: path.dirname(file) };
      });
      // Hash the actual input read by esbuild. A second read can race a source edit.
      if (digests) {
        builder.onLoad({ filter: /.*/, namespace: "file" }, async ({ path: file }) => {
          const contents = await fs.readFile(file);
          digests.set(file, digest(contents));
          return { contents, loader: "default", resolveDir: path.dirname(file) };
        });
      }
    },
  };
}

/**
 * Stage the whole build before replacing any live file. Concurrent readers
 * validate digests against the manifest, which is published last. Roll back
 * earlier replacements if a rename fails (e.g. a locked file on Windows).
 * @param {string} directory
 * @param {{ file: string, data: Uint8Array | string }[]} files
 */
async function publish(directory, files) {
  const stage = await fs.mkdtemp(path.join(directory, ".cavetto-"));
  const entries = [];
  const committed = [];
  let preserve = false;
  try {
    for (const { file, data } of files) {
      const next = path.join(stage, "next-" + path.basename(file));
      const before = path.join(stage, "before-" + path.basename(file));
      const info = await fs.lstat(file).catch(error => {
        if (error.code !== "ENOENT") throw error;
        return null;
      });
      if (info && !info.isFile()) throw new Error("Expected a regular output file at " + file);
      if (info) await fs.copyFile(file, before, fs.constants.COPYFILE_FICLONE);
      await fs.writeFile(next, data, { flag: "wx" });
      entries.push({ file, next, backup: info ? before : null });
    }
    for (const entry of entries) {
      await fs.rename(entry.next, entry.file);
      committed.push(entry);
    }
  } catch (error) {
    const failures = [];
    for (const { file, backup } of committed.reverse()) {
      try {
        if (backup) await fs.rename(backup, file);
        else await fs.unlink(file);
      } catch (rollback) {
        failures.push(rollback);
      }
    }
    if (failures.length) {
      preserve = true;
      throw new AggregateError([error, ...failures], "Build rollback failed. Recovery files remain in " + stage);
    }
    throw error;
  } finally {
    if (!preserve) await fs.rm(stage, { recursive: true, force: true, maxRetries: 3 });
  }
}

/** @param {boolean} release @returns {Record<string, string>} */
export function buildDefines(release) {
  // Scene also runs as an unbundled browser module, where process may be absent.
  const mode = JSON.stringify(release ? "production" : "development");
  return { "process.env.NODE_ENV": mode, "globalThis.process.env.NODE_ENV": mode };
}

/**
 * @param {{
 *   entry: string, output: string, artifactId: string, framework: string, profile: string,
 *   app?: { name: string, version: number, permissions: readonly string[], resourceReview?: { version: 1 } },
 *   acceptedModules?: readonly string[], configBytes?: Uint8Array,
 *   node?: {
 *     loader?: (record: (id: string, contents: string) => void) => import("esbuild").Plugin,
 *     plugin: (record: (id: string, contents: string) => void) => import("esbuild").Plugin,
 *     banner: Record<string, string>
 *   }
 * }} options
 * @returns {Promise<void>}
 */
export async function buildApplication({ entry, output, artifactId, framework, profile, app, acceptedModules = [], configBytes, node }) {
  const release = profile === "release";
  const digests = new Map();
  /** @param {string} id @param {string} contents */
  function record(id, contents) {
    digests.set(path.resolve(id), digest(contents));
  }
  const result = await build({
    entryPoints: [entry],
    outfile: output,
    write: false,
    bundle: true,
    format: "iife",
    platform: "neutral",
    target: "es2020",
    minify: release,
    sourcemap: release ? false : "both",
    metafile: true,
    define: buildDefines(release),
    conditions: release ? ["browser", "module", "default"] : ["development", "browser", "module", "default"],
    plugins: [
      // The default file reader handles all remaining modules after loader hooks.
      ...(node?.loader ? [node.loader(record)] : []),
      solidPlugin(release, app ? "@cavetto/sdk/jsx-runtime" : undefined, digests),
      ...(node ? [node.plugin(record)] : []),
    ],
    banner: node?.banner,
    logLevel: "info",
  });
  const bundle = result.outputFiles.find(file => file.path === path.resolve(output));
  const map = result.outputFiles.find(file => file.path === path.resolve(output + ".map"));
  if (!bundle || (!release && !map)) throw new Error("Incomplete build for " + entry);
  if (result.outputFiles.length !== (release ? 1 : 2)) throw new Error("Only single-file bundles are supported");
  const artifactDigest = digest(bundle.contents);
  if (configBytes) {
    const configFile = path.resolve("cavetto.json");
    const expected = digest(configBytes);
    if (digest(await fs.readFile(configFile)) !== expected
      || (digests.has(configFile) && digests.get(configFile) !== expected)) {
      throw new Error("cavetto.json changed during the build. Please rebuild.");
    }
  }
  const modules = Object.keys(result.metafile.inputs).map(moduleId => {
    if (app && (path.isAbsolute(moduleId) || moduleId.includes("\\") || moduleId.split("/").includes(".."))) {
      throw new Error("Application modules must be installed or located inside the project: " + moduleId);
    }
    const sourceDigest = digests.get(path.resolve(moduleId));
    if (!sourceDigest) throw new Error("Missing input digest for " + moduleId);
    return {
      module_id: moduleId,
      digest: sourceDigest,
      hmr_accepted: !release && acceptedModules.includes(moduleId),
      state_policy: "preserve",
    };
  });
  const manifest = {
    artifact_id: artifactId,
    ...(app && { name: app.name, version: app.version, capabilities: app.permissions }),
    ...(app?.resourceReview && { resourceReview: app.resourceReview }),
    artifact_digest: artifactDigest,
    code_revision: "rev-" + artifactDigest.slice(0, 12),
    framework,
    build_profile: profile,
    artifact_format: "source_js",
    ...(node ? { node_compat: true } : {}),
    sourcemap_file: map ? path.basename(map.path) : null,
    sourcemap_digest: map ? digest(map.contents) : null,
    modules,
  };

  const directory = path.dirname(output);
  await fs.mkdir(directory, { recursive: true });
  if (!(await fs.lstat(directory)).isDirectory()) throw new Error("Expected a real directory at " + directory);
  await publish(directory, [
    ...(map ? [{ file: map.path, data: map.contents }] : []),
    { file: output, data: bundle.contents },
    { file: output + ".manifest.json", data: JSON.stringify(manifest, null, 2) + "\n" },
  ]);
}
