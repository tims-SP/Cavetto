// Shared by the Node build bootstrap and the packaged application CLI.
import babel from "@babel/core";
import { build } from "esbuild";
import { createHash, randomUUID } from "node:crypto";
import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

/** @param {Uint8Array} bytes */
function digest(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

/** @param {string} file */
function workspaceRenderer(file) {
  if (file.startsWith(path.resolve("apps/solid") + path.sep)) return "./solid-renderer.js";
  const relative = path.relative(path.dirname(file), path.resolve("renderers/solid.js")).replaceAll("\\", "/");
  return relative.startsWith(".") ? relative : "./" + relative;
}

// Solid universal preserves the source position of the JSX tag, but creates
// a synthetic createComponent callee. The stack points at that callee. Carry
// the tag's position over to it so nested components resolve to their own line.
function componentLocations(renderer) {
  return {
    name: "cavetto-component-locations",
    post(file) {
      const imports = new Set();
      for (const item of file.ast.program.body) {
        if (item.type !== "ImportDeclaration" || item.source.value !== renderer) continue;
        for (const spec of item.specifiers) {
          if (spec.imported?.name === "createComponent") imports.add(spec.local.name);
        }
      }
      if (!imports.size) return;
      file.path.traverse({
        CallExpression({ node }) {
          if (node.callee.loc || !imports.has(node.callee.name)) return;
          let tag = node.arguments[0];
          while (tag?.type === "MemberExpression") tag = tag.object;
          if (tag?.loc) node.callee.loc = tag.loc;
        },
      });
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
 * A watcher treats the manifest as the commit point. Never truncate a live bundle.
 * @param {string} file
 * @param {Uint8Array | string} data
 */
async function publish(file, data) {
  const temporary = file + "." + randomUUID() + ".tmp";
  try {
    await fs.writeFile(temporary, data, { flag: "wx" });
    await fs.rename(temporary, file);
  } finally {
    await fs.rm(temporary, { force: true });
  }
}

/**
 * @param {{
 *   entry: string, output: string, artifactId: string, framework: string, profile: string,
 *   app?: { name: string, version: number, permissions: readonly string[] },
 *   acceptedModules?: readonly string[], configBytes?: Uint8Array
 * }} options
 * @returns {Promise<void>}
 */
export async function buildApplication({ entry, output, artifactId, framework, profile, app, acceptedModules = [], configBytes }) {
  const release = profile === "release";
  const digests = new Map();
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
    define: { "process.env.NODE_ENV": JSON.stringify(release ? "production" : "development") },
    conditions: release ? ["browser", "module", "default"] : ["development", "browser", "module", "default"],
    plugins: [solidPlugin(release, app ? "@cavetto/sdk/jsx-runtime" : undefined, digests)],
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
    artifact_digest: artifactDigest,
    code_revision: "rev-" + artifactDigest.slice(0, 12),
    framework,
    build_profile: profile,
    artifact_format: "source_js",
    sourcemap_file: map ? path.basename(map.path) : null,
    sourcemap_digest: map ? digest(map.contents) : null,
    modules,
  };

  const directory = path.dirname(output);
  await fs.mkdir(directory, { recursive: true });
  if (!(await fs.lstat(directory)).isDirectory()) throw new Error("Expected a real directory at " + directory);
  if (map) await publish(map.path, map.contents);
  await publish(output, bundle.contents);
  await publish(output + ".manifest.json", JSON.stringify(manifest, null, 2) + "\n");
}
